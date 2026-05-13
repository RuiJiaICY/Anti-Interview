import ReactDOM from 'react-dom/client';
import App from './App';
import { ErrorBoundary } from './components/ErrorBoundary';
import { createTauriAdapter } from './lib/tauri-adapter';
import { invoke } from '@tauri-apps/api/core';
import './styles/global.css';

if (!window.electronAPI) {
  (window as any).electronAPI = createTauriAdapter();
}

// Forward console.log / console.error to the Rust terminal so ASR diagnostics
// surface in the same `cargo tauri dev` window as backend logs. Only wraps
// log/error/warn — debug/info stay in DevTools-only.
const _origLog = console.log.bind(console);
const _origErr = console.error.bind(console);
const _origWarn = console.warn.bind(console);
const fmt = (args: unknown[]) =>
  args
    .map((a) => {
      if (typeof a === 'string') return a;
      try { return JSON.stringify(a); } catch { return String(a); }
    })
    .join(' ');
console.log = (...args) => { _origLog(...args); invoke('frontend_log', { level: 'log', message: fmt(args) }).catch(() => {}); };
console.error = (...args) => { _origErr(...args); invoke('frontend_log', { level: 'err', message: fmt(args) }).catch(() => {}); };
console.warn = (...args) => { _origWarn(...args); invoke('frontend_log', { level: 'warn', message: fmt(args) }).catch(() => {}); };

ReactDOM.createRoot(document.getElementById('root')!).render(
  <ErrorBoundary>
    <App />
  </ErrorBoundary>,
);
