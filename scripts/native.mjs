/*!
 * SPDX-FileCopyrightText: 2026 KHWLGH
 * SPDX-License-Identifier: GPL-3.0-only
 * For original project contributions; see COPYRIGHT.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { delimiter, join, resolve } from 'node:path';

const env = { ...process.env };
const output = (command, ...args) => execFileSync(command, args, { encoding: 'utf8', env }).trim();

// Build tools are private to this checkout. Both Cargo's host builds and
// target builds need the GNU toolchain (gpui embeds its own manifest).
function useWindowsZig() {
  const target = 'x86_64-pc-windows-gnu';
  if (!output('rustc', '-vV').includes('host: ' + target)) env.RUSTUP_TOOLCHAIN = 'stable-' + target;
  const root = resolve(env.CARGO_TARGET_DIR || 'target');
  env.ZIG_GLOBAL_CACHE_DIR ??= join(root, 'zig-cache');
  env.CARGO_ZIGBUILD_CACHE_DIR ??= join(root, 'zigbuild-cache');
  const version = output('zig', 'version');
  const adapter = output('cargo-zigbuild', '--version');
  const source = 'scripts/windows-tools.c';
  const key = createHash('sha256').update(readFileSync(source)).update(version).digest('hex').slice(0, 16);
  const tools = join(root, 'zig-tools', key);
  if (!existsSync(tools)) {
    mkdirSync(root, { recursive: true });
    const stage = mkdtempSync(join(root, 'zig-tools-'));
    try {
      const cc = join(stage, 'zig-cc.exe');
      // Throw on failure so the staging directory is cleaned in finally.
      execFileSync(
        'zig',
        ['cc', '-target', 'x86_64-windows-gnu', '-Os', '-s', '-municode', source, '-o', cc, '-ld3dcompiler_47'],
        { stdio: 'inherit', env },
      );
      for (const tool of ['zig-c++', 'zig-ar', 'zig-ranlib', 'dlltool', 'windres', 'gpui-fxc']) {
        copyFileSync(cc, join(stage, tool + '.exe'));
      }
      mkdirSync(join(root, 'zig-tools'), { recursive: true });
      try {
        renameSync(stage, tools);
      } catch (error) {
        if (!existsSync(tools)) throw error;
      }
    } finally {
      rmSync(stage, { recursive: true, force: true });
    }
  }
  const pathKey = Object.keys(env).find((key) => key.toUpperCase() === 'PATH') ?? 'PATH';
  env[pathKey] = tools + delimiter + env[pathKey];
  env.CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = join(tools, 'zig-cc.exe');
  env.CC_x86_64_pc_windows_gnu = join(tools, 'zig-cc.exe');
  env.CXX_x86_64_pc_windows_gnu = join(tools, 'zig-c++.exe');
  env.AR_x86_64_pc_windows_gnu = join(tools, 'zig-ar.exe');
  env.RANLIB_x86_64_pc_windows_gnu = join(tools, 'zig-ranlib.exe');
  env.GPUI_FXC_PATH ??= join(tools, 'gpui-fxc.exe');
  console.error(`Windows · ${target} · zig cc/rc ${version} · ${adapter}`);
}

if (process.platform === 'win32') useWindowsZig();

function run(command, ...args) {
  const result = spawnSync(command, args, { stdio: 'inherit', env });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

const [task, ...args] = process.argv.slice(2);
const cargo = (...args) => run('cargo', ...args);
const node = (...args) => run(process.execPath, ...args);
const cli = 'node_modules/@tauri-apps/cli/tauri.js';
// Both hosts embed their assets. A dev-server URL would leave the WebView
// debug binary dependent on the CLI after it exits, breaking standalone A/B runs.
const devFlags = args.includes('--no-dev-server') ? [] : ['--no-dev-server'];

// "tauri build" activates tauri/custom-protocol even when tauri is optional.
// Compile the native binary independently, then give it to the locked bundler.
function buildNative(args) {
  const separator = args.indexOf('--');
  const bundler = separator < 0 ? args : args.slice(0, separator);
  const compiler = separator < 0 ? [] : args.slice(separator + 1);
  const build = ['build', '--locked', '-p', 'lapower', '--bin', 'lapower'];
  if (!bundler.includes('--debug') && !bundler.includes('-d')) build.push('--release');
  for (const [index, flag] of bundler.entries()) {
    if (['--target', '-t', '--features', '-f'].includes(flag)) {
      if (!bundler[index + 1]) throw new Error('Missing value for ' + flag);
      build.push(flag === '-f' ? '--features' : flag === '-t' ? '--target' : flag, bundler[index + 1]);
    } else if (flag.startsWith('--target=') || flag.startsWith('--features=')) build.push(flag);
  }
  node('scripts/build-dist.mjs', '--minify');
  cargo(...build, ...compiler.filter((option) => option !== '--locked'));
  if (!bundler.includes('--no-bundle')) node(cli, 'bundle', '--no-binary-patching', ...bundler);
}

switch (task) {
  case 'cargo':
    cargo(...args);
    break;
  case 'dev':
    node(cli, task, ...devFlags, ...args);
    break;
  case 'build':
    buildNative(args);
    break;
  case 'webview':
    node(cli, 'dev', ...devFlags, ...args, '--features', 'webview', '--', '--', '--webview');
    break;
  case 'check':
    node('scripts/build-dist.mjs');
    cargo('fmt', '--check', '--all');
    cargo('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings');
    cargo('test', '--workspace');
    break;
  case 'bench':
    node('scripts/build-dist.mjs');
    node('bench/gpui.mjs', ...args);
    break;
  case 'window':
    node('scripts/build-dist.mjs');
    node('bench/gpui.mjs', '--window', ...args);
    break;
  default:
    throw new Error('Unknown native task ' + task);
}
