import { test, afterEach } from 'node:test';
import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import { readFileSync, existsSync } from 'node:fs';
import { fileURLToPath, pathToFileURL } from 'node:url';
import path from 'node:path';
import ts from 'typescript';
import { JSDOM } from 'jsdom';

registerHooks({
  resolve(specifier, context, next) {
    if (specifier === '@tauri-apps/api/core') return { url: 'data:text/javascript,export const isTauri=()=>globalThis.__nativeTauri;', shortCircuit: true };
    if (specifier === '@tauri-apps/api/window') return { url: 'data:text/javascript,export const getCurrentWindow=()=>globalThis.__nativeWindow;', shortCircuit: true };
    if (specifier === '@tauri-apps/api/event') return { url: 'data:text/javascript,export async function listen(name,callback){const handlers=globalThis.__nativeHandlers;handlers.add(callback);if(globalThis.__nativeListenGate)await globalThis.__nativeListenGate;return()=>handlers.delete(callback)}', shortCircuit: true };
    let target;
    if (specifier.startsWith('@/')) target = path.resolve('src', specifier.slice(2));
    else if (specifier.startsWith('.') && context.parentURL?.startsWith('file:')) target = path.resolve(path.dirname(fileURLToPath(context.parentURL)), specifier);
    if (target) for (const suffix of ['', '.ts', '.tsx']) {
      if (/\.tsx?$/.test(target + suffix) && existsSync(target + suffix)) return { url: pathToFileURL(target + suffix).href, shortCircuit: true };
    }
    return next(specifier, context);
  },
  load(url, context, next) {
    if (url.startsWith('file:') && /\.tsx?$/.test(url)) return { format: 'module', shortCircuit: true,
      source: ts.transpileModule(readFileSync(fileURLToPath(url), 'utf8'), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.ReactJSX } }).outputText };
    return next(url, context);
  }
});
const dom = new JSDOM('<!doctype html><div id="root"></div>', { pretendToBeVisual: true });
Object.assign(globalThis, { window: dom.window, document: dom.window.document, IS_REACT_ACT_ENVIRONMENT: true });
const { createElement, act } = await import('react');
const { createRoot } = await import('react-dom/client');
const { useWindowVisibility } = await import('./useWindowVisibility.ts');
let root;
globalThis.__nativeHandlers = new Set();

/** 通过真实 React effect 验证文档与原生窗口可见性传播。 */
function Harness() {
  const visible = useWindowVisibility();
  return createElement('output', null, String(visible));
}

/** 初始化一次窗口监听，不依赖真实桌面运行时。 */
async function mount(nativeWindow = { isVisible: async () => true, isMinimized: async () => false }) {
  globalThis.__nativeTauri = true;
  globalThis.__nativeWindow = nativeWindow;
  root = createRoot(document.getElementById('root'));
  await act(async () => root.render(createElement(Harness)));
}

/** 向 hook 发出与原生 Host 相同的可见性消息。 */
async function nativeVisible(payload) {
  await act(async () => { for (const handler of globalThis.__nativeHandlers) handler({ payload }); });
}

/** 浏览器可见性必须与原生窗口状态同时满足。 */
async function documentVisible(visible) {
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: visible ? 'visible' : 'hidden' });
  await act(async () => document.dispatchEvent(new window.Event('visibilitychange')));
}

const visible = () => document.querySelector('output')?.textContent;
afterEach(async () => {
  if (root) await act(async () => root.unmount()); root = null;
  globalThis.__nativeHandlers.clear(); globalThis.__nativeListenGate = null;
  await documentVisible(true);
});

test('native hide, minimize and document visibility compose without resuming a hidden native window', async () => {
  await mount(); assert.equal(visible(), 'true');
  await nativeVisible(false); assert.equal(visible(), 'false');
  await documentVisible(false); await documentVisible(true); assert.equal(visible(), 'false');
  await nativeVisible(true); assert.equal(visible(), 'true');
  await documentVisible(false); assert.equal(visible(), 'false');
  await nativeVisible(true); assert.equal(visible(), 'false');
  await documentVisible(true); assert.equal(visible(), 'true');
  await nativeVisible('invalid'); assert.equal(visible(), 'true');
});

test('initial minimized state pauses polling and late initialization cannot overwrite a newer hide event', async () => {
  await mount({ isVisible: async () => true, isMinimized: async () => true });
  assert.equal(visible(), 'false');
  await act(async () => root.unmount()); root = null;
  const pendingVisible = Promise.withResolvers(); const pendingMinimized = Promise.withResolvers();
  await mount({ isVisible: () => pendingVisible.promise, isMinimized: () => pendingMinimized.promise });
  await nativeVisible(false);
  await act(async () => { pendingVisible.resolve(true); pendingMinimized.resolve(false); });
  assert.equal(visible(), 'false');
  await nativeVisible(true); assert.equal(visible(), 'true');
});

test('late native listener registration is cleaned after unmount', async () => {
  const gate = Promise.withResolvers(); globalThis.__nativeListenGate = gate.promise;
  await mount(); assert.equal(globalThis.__nativeHandlers.size, 1);
  await act(async () => root.unmount()); root = null;
  await act(async () => gate.resolve());
  assert.equal(globalThis.__nativeHandlers.size, 0);
});

test('unavailable initial native query retains document visibility and later native messages', async () => {
  await mount({ isVisible: async () => { throw new Error('window unavailable'); }, isMinimized: async () => false });
  assert.equal(visible(), 'true');
  await documentVisible(false); assert.equal(visible(), 'false');
  await documentVisible(true); assert.equal(visible(), 'true');
  await nativeVisible(false); assert.equal(visible(), 'false');
});
