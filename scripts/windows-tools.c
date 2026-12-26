// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//
// Cargo, cc-rs and embed-resource expect individual executables. Forward the
// original command line (including rustc response files) without a shell.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <d3dcompiler.h>
#include <stdio.h>
#include <wchar.h>

static int run(wchar_t *command) {
    STARTUPINFOW startup = {.cb = sizeof(startup)};
    PROCESS_INFORMATION child;
    if (!CreateProcessW(NULL, command, NULL, NULL, TRUE, 0, NULL, NULL, &startup, &child)) {
        fwprintf(stderr, L"Cannot start Zig (Windows error %lu)\n", GetLastError());
        return 1;
    }
    CloseHandle(child.hThread);
    DWORD code = 1;
    WaitForSingleObject(child.hProcess, INFINITE);
    GetExitCodeProcess(child.hProcess, &code);
    CloseHandle(child.hProcess);
    return (int)code;
}

// Translate the windres options emitted by the locked embed-resource crate.
// Its output has an .a suffix but must contain one COFF resource object.
static int resource(int argc, wchar_t **argv) {
    const wchar_t *input = NULL;
    const wchar_t *output = NULL;
    wchar_t command[32768] = L"zig rc /:auto-includes gnu /:output-format coff /:target x86_64";
    size_t length = wcslen(command);
    for (int i = 1; i < argc; ++i) {
        const wchar_t *key = argv[i];
        if (!wcscmp(key, L"--output-format=coff")) continue;
        if (++i == argc) return 2;
        const wchar_t *value = argv[i];
        if (!wcscmp(key, L"--input")) {
            input = value;
        } else if (!wcscmp(key, L"--output")) {
            output = value;
        } else if (!wcscmp(key, L"--target")) {
            if (wcsncmp(value, L"x86_64", 6) && wcscmp(value, L"pe-x86-64")) return 2;
        } else {
            if (!wcscmp(key, L"--include-dir")) key = L"-I";
            if (wcscmp(key, L"-I") && wcscmp(key, L"-D") && wcscmp(key, L"-c")) return 2;
            int written = swprintf(command + length, _countof(command) - length, L" %ls \"%ls\"", key, value);
            if (written < 0 || (size_t)written >= _countof(command) - length) return 2;
            length += written;
        }
    }
    if (!input || !output) return 2;
    int written = swprintf(command + length, _countof(command) - length, L" /fo \"%ls\" -- \"%ls\"", output, input);
    if (written < 0 || (size_t)written >= _countof(command) - length) return 2;
    return run(command);
}

// GPUI supplies the source, stage, entry point and optimization level.
// D3DCompileFromFile loads the same shader model 4.1 compiler as fxc.
static int shader(int argc, wchar_t **argv) {
    char stage[64] = {0}, entry[128] = {0};
    const wchar_t *output = NULL;
    UINT flags = 0;
    for (int i = 1; i < argc - 1; ++i) {
        const wchar_t *key = argv[i];
        if (!wcscmp(key, L"/nologo")) continue;
        if (!wcscmp(key, L"/O3")) flags |= D3DCOMPILE_OPTIMIZATION_LEVEL3;
        else if (!wcscmp(key, L"/Od")) flags |= D3DCOMPILE_SKIP_OPTIMIZATION;
        else if (!wcscmp(key, L"/Zi")) flags |= D3DCOMPILE_DEBUG;
        else if (!wcscmp(key, L"/Fo")) output = argv[++i];
        else if (!wcscmp(key, L"/T")) {
            if (!WideCharToMultiByte(CP_UTF8, 0, argv[++i], -1, stage, sizeof(stage), NULL, NULL)) return 2;
        } else if (!wcscmp(key, L"/E")) {
            if (!WideCharToMultiByte(CP_UTF8, 0, argv[++i], -1, entry, sizeof(entry), NULL, NULL)) return 2;
        } else {
            fwprintf(stderr, L"Unsupported GPUI shader option: %ls\n", key);
            return 2;
        }
    }
    if (!output || !*entry || !*stage) return 2;
    ID3DBlob *code = NULL, *diagnostics = NULL;
    HRESULT result = D3DCompileFromFile(argv[argc - 1], NULL, D3D_COMPILE_STANDARD_FILE_INCLUDE,
                                        entry, stage, flags, 0, &code, &diagnostics);
    if (diagnostics) {
        fwrite(diagnostics->lpVtbl->GetBufferPointer(diagnostics), 1,
               diagnostics->lpVtbl->GetBufferSize(diagnostics), stderr);
        diagnostics->lpVtbl->Release(diagnostics);
    }
    if (SUCCEEDED(result)) result = D3DWriteBlobToFile(code, output, TRUE);
    if (code) code->lpVtbl->Release(code);
    if (FAILED(result)) fprintf(stderr, "GPUI shader %s failed (0x%08lx)\n", entry, (unsigned long)result);
    return FAILED(result);
}

int wmain(int argc, wchar_t **argv) {
    wchar_t name[_MAX_FNAME];
    if (_wsplitpath_s(argv[0], NULL, 0, NULL, 0, name, _countof(name), NULL, 0)) return 2;
    if (!wcscmp(name, L"windres")) return resource(argc, argv);
    if (!wcscmp(name, L"gpui-fxc")) return shader(argc, argv);

    const wchar_t *tool = !wcsncmp(name, L"zig-", 4) ? name + 4 : name;
    const wchar_t *args = GetCommandLineW();
    if (*args == L'"') {
        ++args;
        args += wcscspn(args, L"\"");
        if (*args) ++args;
    } else {
        args += wcscspn(args, L" \t");
    }
    // cargo-zigbuild translates rustc's GNU runtime flags and response files
    // to the libc and compiler-rt libraries shipped with Zig.
    const int compiler = !wcscmp(tool, L"cc") || !wcscmp(tool, L"c++");
    wchar_t command[32768];
    const wchar_t *format = compiler ? L"cargo-zigbuild zig %ls -- -target x86_64-windows-gnu%ls" : L"zig %ls%ls";
    int written = swprintf(command, _countof(command), format, tool, args);
    if (written < 0 || (size_t)written >= _countof(command)) return 2;
    return run(command);
}
