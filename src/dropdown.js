// @ts-check
/*!
 * SPDX-FileCopyrightText: 2026 KHWLGH
 * SPDX-License-Identifier: GPL-3.0-only
 * For original project contributions; see COPYRIGHT.
 */
/**
 * @file 自定义下拉组件 — 替换原生 <select> 的弹出列表。
 *
 * Linux/WebKitGTK 下 <select> 展开后的选项列表由 GTK 原生控件绘制，CSS 完全
 * 作用不到，深色主题里永远是白底。这里保留原生 <select> 作为唯一数据源
 * （既有代码继续用 .value / .options / .selectedIndex / 'change'，无需改动），
 * 隐藏原生控件，并用纯 DOM 的按钮和列表接管交互。
 *
 * 三个同步方向：
 * - DOM 变更（增删 option、disabled）→ MutationObserver → 重绘
 * - 代码赋值（.value / .selectedIndex）→ 实例上的属性拦截 → 重绘
 * - 用户点选 → 写回原生 select → 派发 bubbles 的 'change'
 */

import { t } from './i18n.js';

const selectProto = HTMLSelectElement.prototype;
const nativeValue = /** @type {PropertyDescriptor} */ (Object.getOwnPropertyDescriptor(selectProto, 'value'));
const nativeIndex = /** @type {PropertyDescriptor} */ (Object.getOwnPropertyDescriptor(selectProto, 'selectedIndex'));

/** 已增强过的 select，避免重复包装。 @type {WeakSet<HTMLSelectElement>} */
const enhanced = new WeakSet();

/** 同一时刻只允许一个菜单展开。 @type {Dropdown|null} */
let openDropdown = null;

let globalsInstalled = false;
let uid = 0;

/** 读取原生 selectedIndex，绕过实例上的拦截器。 @param {HTMLSelectElement} el @returns {number} */
function readIndex(el) {
  return Number(nativeIndex.get?.call(el) ?? -1);
}

/** 写入原生 selectedIndex，绕过实例上的拦截器（避免重复 sync）。 @param {HTMLSelectElement} el @param {number} i */
function writeIndex(el, i) {
  nativeIndex.set?.call(el, i);
}

/** @param {string} text */
function normalizeSearch(text) {
  return text.trim().normalize('NFKC').toLowerCase();
}

class Dropdown {
  /** @param {HTMLSelectElement} select */
  constructor(select) {
    uid += 1;
    this.id = `cs-${uid}`;
    this.select = select;
    /** 菜单是否展开。 */
    this.isOpen = false;
    /** 键盘/悬停高亮项下标（与选中项相互独立）。 */
    this.activeIndex = -1;
    /** 首字母跳转缓冲。 */
    this.typeBuffer = '';
    /** @type {ReturnType<typeof setTimeout>|undefined} */
    this.typeTimer = undefined;
    this.query = '';
    this.search = select.dataset.searchable ? document.createElement('input') : null;
    this.empty = this.search ? document.createElement('div') : null;

    this.wrapper = document.createElement('div');
    this.wrapper.className = 'cs';

    this.button = document.createElement('button');
    this.button.type = 'button';
    // 沿用 select 原有的外观类（.ribbon-select 等），关闭态视觉完全一致。
    this.button.className = `cs-button ${select.className}`.trim();
    this.button.id = `${this.id}-button`;
    if (!this.search) this.button.setAttribute('role', 'combobox');
    this.button.setAttribute('aria-haspopup', this.search ? 'dialog' : 'listbox');
    this.button.setAttribute('aria-expanded', 'false');
    if (select.title) this.button.title = select.title;

    this.label = document.createElement('span');
    this.label.className = 'cs-label';
    const arrow = document.createElement('span');
    arrow.className = 'cs-arrow';
    arrow.setAttribute('aria-hidden', 'true');
    this.button.append(this.label, arrow);

    // A modal makes body siblings inert; its menus must belong to the same dialog.
    this.menu = document.createElement('div');
    this.menu.className = 'cs-menu';
    this.menu.id = `${this.id}-menu`;
    this.list = this.search ? document.createElement('div') : this.menu;
    this.list.setAttribute('role', 'listbox');
    if (this.search && this.empty) {
      this.menu.classList.add('cs-menu-searchable');
      this.menu.setAttribute('role', 'dialog');
      this.list.className = 'cs-results';
      this.list.id = `${this.id}-results`;
      this.search.type = 'search';
      this.search.className = 'ribbon-input cs-search';
      this.search.setAttribute('role', 'combobox');
      this.search.setAttribute('aria-autocomplete', 'list');
      this.search.setAttribute('aria-expanded', 'true');
      this.search.setAttribute('aria-controls', this.list.id);
      this.empty.className = 'cs-empty';
      this.empty.setAttribute('role', 'status');
      this.menu.append(this.search, this.list, this.empty);
      this.search.addEventListener('input', () => {
        this.query = normalizeSearch(this.search?.value ?? '');
        this.activeIndex = -1;
        this.list.scrollTop = 0;
        this.renderMenu();
      });
      this.search.addEventListener('keydown', (e) => this.onKeydown(e));
    }
    this.ownerDialog = select.closest('dialog');
    this.ownerDialog?.addEventListener('close', () => this.close());
    this.ownerDialog?.addEventListener('cancel', (event) => {
      if (!this.isOpen) return;
      event.preventDefault();
      this.close();
      this.button.focus();
    });
    this.ownerDialog?.addEventListener('animationend', () => {
      if (this.isOpen) this.position();
    });

    const labels = Array.from(select.labels ?? []);
    select.parentNode?.insertBefore(this.wrapper, select);
    this.wrapper.append(select, this.button);
    select.hidden = true;
    for (const label of labels) label.htmlFor = this.button.id;

    this.button.addEventListener('click', () => this.toggle());
    this.button.addEventListener('keydown', (e) => this.onKeydown(e));
    this.menu.addEventListener('pointerdown', (event) => {
      if (event.target instanceof Element && event.target.closest('.cs-option')) event.preventDefault();
    });
    this.menu.addEventListener('click', (e) => this.onMenuClick(e));
    this.menu.addEventListener('pointermove', (e) => this.onMenuHover(e));

    // option 的增删改、以及 select/option 上的 disabled 变化都要反映到按钮和菜单。
    this.observer = new MutationObserver(() => this.sync());
    this.observer.observe(select, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
      attributeFilter: ['disabled', 'hidden', 'selected', 'value', 'title', 'aria-label'],
    });

    // .value / .selectedIndex 是属性赋值，不反映到 attribute，MutationObserver 看不到，
    // 只能在实例上拦截（原型上的行为保持不变）。
    const self = this;
    Object.defineProperty(select, 'value', {
      configurable: true,
      enumerable: true,
      get() {
        return nativeValue.get?.call(this);
      },
      set(v) {
        nativeValue.set?.call(this, v);
        self.sync();
      },
    });
    Object.defineProperty(select, 'selectedIndex', {
      configurable: true,
      enumerable: true,
      get() {
        return nativeIndex.get?.call(this);
      },
      set(v) {
        nativeIndex.set?.call(this, v);
        self.sync();
      },
    });

    this.sync();
  }

  /** 把原生 select 的当前状态刷到按钮和菜单上。 */
  sync() {
    const opt = this.select.options[readIndex(this.select)];
    this.label.textContent = opt ? opt.textContent : '';
    this.button.disabled = this.select.disabled;
    this.button.title = this.select.title;
    const label = this.select.getAttribute('aria-label') || this.select.title;
    if (label) {
      this.button.setAttribute('aria-label', label);
      this.list.setAttribute('aria-label', label);
      if (this.search) this.menu.setAttribute('aria-label', label);
    }
    if (this.select.disabled && this.isOpen) this.close();
    if (this.isOpen) this.renderMenu();
  }

  /** 按当前 options 重建菜单项。 */
  renderMenu() {
    const selected = readIndex(this.select);
    this.list.textContent = '';
    for (const [i, opt] of Array.from(this.select.options).entries()) {
      if (!this.matches(opt)) continue;
      const item = document.createElement('div');
      item.className = 'cs-option';
      item.id = `${this.id}-opt-${i}`;
      item.setAttribute('role', 'option');
      item.dataset.index = String(i);
      item.textContent = opt.textContent;
      if (opt.disabled) item.setAttribute('aria-disabled', 'true');
      if (i === selected) {
        item.classList.add('is-selected');
        item.setAttribute('aria-selected', 'true');
      } else {
        item.setAttribute('aria-selected', 'false');
      }
      this.list.appendChild(item);
    }
    if (this.search && this.empty) {
      const label = t(this.select.dataset.searchable ?? '');
      this.search.placeholder = label;
      this.search.setAttribute('aria-label', label);
      this.empty.hidden = this.list.childElementCount > 0;
      if (!this.empty.hidden) this.empty.textContent = t('optionSearchEmpty');
    }
    this.setActive(this.canSelect(this.activeIndex) ? this.activeIndex : this.nextEnabled(-1, 1));
  }

  /** @param {HTMLOptionElement} option */
  matches(option) {
    return !option.hidden && (!this.query || normalizeSearch(option.label).includes(this.query));
  }

  /** @param {number} index */
  canSelect(index) {
    const option = this.select.options[index];
    return Boolean(option && !option.disabled && this.matches(option));
  }

  toggle() {
    if (this.isOpen) this.close();
    else this.open();
  }

  open() {
    if (this.isOpen || this.select.disabled || this.select.options.length === 0) return;
    openDropdown?.close();
    this.isOpen = true;
    this.activeIndex = readIndex(this.select);
    this.renderMenu();
    (this.ownerDialog ?? document.body).appendChild(this.menu);
    this.position();
    this.button.setAttribute('aria-expanded', 'true');
    this.button.setAttribute('aria-controls', this.menu.id);
    this.setActive(this.activeIndex);
    openDropdown = this;
    this.search?.focus({ preventScroll: true });
  }

  close() {
    if (!this.isOpen) return;
    this.isOpen = false;
    this.menu.remove();
    clearTimeout(this.typeTimer);
    this.typeBuffer = '';
    this.query = '';
    if (this.search) this.search.value = '';
    this.button.setAttribute('aria-expanded', 'false');
    this.button.removeAttribute('aria-controls');
    this.button.removeAttribute('aria-activedescendant');
    this.search?.removeAttribute('aria-activedescendant');
    if (openDropdown === this) openDropdown = null;
  }

  /** 把菜单定位到按钮下方；下方空间不够时翻到上方。 */
  position() {
    const r = this.button.getBoundingClientRect();
    const gap = 8;
    this.menu.style.left = '0px';
    this.menu.style.top = '0px';
    this.menu.style.minWidth = '';
    this.menu.style.maxHeight = '';
    // Convert viewport pixels to the menu's coordinate system, including CSS zoom
    // and the dialog's opening transform (fixed children then use that ancestor).
    const origin = this.menu.getBoundingClientRect();
    const scaleX = origin.width / this.menu.offsetWidth || 1;
    const scaleY = origin.height / this.menu.offsetHeight || 1;
    if (this.search) this.menu.style.width = `${Math.min(r.width, window.innerWidth - gap * 2) / scaleX}px`;
    else this.menu.style.minWidth = `${r.width / scaleX}px`;
    const offset = 4;
    const below = Math.max(0, window.innerHeight - r.bottom - gap - offset);
    const above = Math.max(0, r.top - gap - offset);
    const needed = this.menu.getBoundingClientRect().height;
    const upwards = needed > below && above > below;
    const available = upwards ? above : below;
    this.menu.style.maxHeight = `${available / scaleY}px`;
    const bounds = this.menu.getBoundingClientRect();
    const top = upwards ? Math.max(gap, r.top - bounds.height - offset) : r.bottom + offset;
    const left = Math.max(gap, Math.min(r.left, window.innerWidth - bounds.width - gap));
    this.menu.style.top = `${(top - origin.top) / scaleY}px`;
    this.menu.style.left = `${(left - origin.left) / scaleX}px`;
  }

  /** @param {number} i */
  setActive(i) {
    this.activeIndex = i;
    for (const el of Array.from(this.list.children)) {
      el.classList.toggle('is-active', Number(/** @type {HTMLElement} */ (el).dataset.index) === i);
    }
    const control = this.search ?? this.button;
    const item = /** @type {HTMLElement|null} */ (this.list.querySelector(`[data-index="${i}"]`));
    if (item) {
      if (item.offsetTop < this.list.scrollTop) this.list.scrollTop = item.offsetTop;
      else if (item.offsetTop + item.offsetHeight > this.list.scrollTop + this.list.clientHeight)
        this.list.scrollTop = item.offsetTop + item.offsetHeight - this.list.clientHeight;
      control.setAttribute('aria-activedescendant', item.id);
    } else {
      control.removeAttribute('aria-activedescendant');
    }
  }

  /**
   * 从 from 起按 step 方向找下一个可选项，跳过 disabled。找不到返回 -1。
   * @param {number} from @param {number} step @returns {number}
   */
  nextEnabled(from, step) {
    for (let i = from + step; i >= 0 && i < this.select.options.length; i += step) {
      if (this.canSelect(i)) return i;
    }
    return -1;
  }

  /** @param {number} step */
  moveActive(step) {
    const next = this.nextEnabled(this.activeIndex, step);
    if (next >= 0) this.setActive(next);
  }

  /**
   * 选中某项并派发 change（与原生 select 的行为一致：仅在值真正变化时派发）。
   * @param {number} i
   */
  commit(i) {
    if (!this.canSelect(i)) return;
    const changed = readIndex(this.select) !== i;
    writeIndex(this.select, i);
    this.close();
    this.button.focus();
    this.sync();
    if (changed) this.select.dispatchEvent(new Event('change', { bubbles: true }));
  }

  /** @param {Event} e @returns {number} 事件目标对应的选项下标，-1 表示不在选项上 */
  indexFromEvent(e) {
    const el = /** @type {HTMLElement|null} */ (e.target);
    const item = el?.closest('.cs-option');
    if (!item) return -1;
    return Number(/** @type {HTMLElement} */ (item).dataset.index);
  }

  /** @param {MouseEvent} e */
  onMenuClick(e) {
    const i = this.indexFromEvent(e);
    if (i >= 0) this.commit(i);
  }

  /** @param {PointerEvent} e */
  onMenuHover(e) {
    const i = this.indexFromEvent(e);
    if (i !== this.activeIndex && this.canSelect(i)) this.setActive(i);
  }

  /** @param {KeyboardEvent} e */
  onKeydown(e) {
    if (e.isComposing) return;
    const k = e.key;
    const editing = e.currentTarget === this.search;
    if (!this.isOpen) {
      if (k === 'ArrowDown' || k === 'ArrowUp' || k === 'Enter' || k === ' ') {
        e.preventDefault();
        this.open();
      }
      return;
    }
    switch (k) {
      case 'Escape':
        e.preventDefault();
        e.stopPropagation();
        this.close();
        this.button.focus();
        break;
      case 'Enter':
      case ' ':
        if (editing && k === ' ') break;
        e.preventDefault();
        this.commit(this.activeIndex);
        break;
      case 'ArrowDown':
        e.preventDefault();
        this.moveActive(1);
        break;
      case 'ArrowUp':
        e.preventDefault();
        this.moveActive(-1);
        break;
      case 'Home':
        if (editing) break;
        e.preventDefault();
        this.setActive(this.nextEnabled(-1, 1));
        break;
      case 'End':
        if (editing) break;
        e.preventDefault();
        this.setActive(this.nextEnabled(this.select.options.length, -1));
        break;
      case 'Tab':
        this.close();
        if (editing) this.button.focus({ preventScroll: true });
        break;
      default:
        if (!editing && k.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) this.typeahead(k);
    }
  }

  /** 首字母跳转，1 秒内连续输入视为同一次查询。 @param {string} ch */
  typeahead(ch) {
    this.typeBuffer += ch.toLowerCase();
    clearTimeout(this.typeTimer);
    this.typeTimer = setTimeout(() => {
      this.typeBuffer = '';
    }, 1000);

    const opts = Array.from(this.select.options);
    const start = this.activeIndex + (this.typeBuffer.length > 1 ? 0 : 1);
    for (let n = 0; n < opts.length; n += 1) {
      const i = (start + n) % opts.length;
      const text = (opts[i].textContent || '').trim().toLowerCase();
      if (!opts[i].disabled && !opts[i].hidden && text.startsWith(this.typeBuffer)) {
        this.setActive(i);
        return;
      }
    }
  }
}

/** 展开态下的全局关闭逻辑，只装一次。 */
function installGlobalListeners() {
  if (globalsInstalled) return;
  globalsInstalled = true;

  document.addEventListener(
    'pointerdown',
    (e) => {
      const d = openDropdown;
      if (!d) return;
      const t = /** @type {Node} */ (e.target);
      if (d.menu.contains(t) || d.button.contains(t)) return;
      d.close();
    },
    true,
  );
  // 尺寸或滚动一变，fixed 定位就会漂移，直接关掉最省事。
  window.addEventListener('resize', () => openDropdown?.close());
  window.addEventListener(
    'scroll',
    (event) => {
      const target = event.target;
      if (target instanceof Node && openDropdown?.menu.contains(target)) return;
      openDropdown?.close();
    },
    true,
  );
}

/**
 * 把 root 下所有原生 <select> 换成自定义下拉。可重复调用，已处理过的会跳过。
 * @param {ParentNode} [root]
 * @returns {number} 本次新增强的数量
 */
export function enhanceSelects(root = document) {
  installGlobalListeners();
  let n = 0;
  for (const el of Array.from(root.querySelectorAll('select'))) {
    if (enhanced.has(el)) continue;
    enhanced.add(el);
    new Dropdown(el);
    n += 1;
  }
  return n;
}
