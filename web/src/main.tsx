import React from 'react';
import ReactDOM from 'react-dom/client';
import { App } from './App';
import { ErrorBoundary } from './components/ErrorBoundary';
import { ConfirmProvider } from './components/ui/ConfirmDialog';
import { TooltipProvider } from './components/ui/Tooltip';
import './styles/fonts.css';
import './index.css';

const CHUNK_RELOAD_KEY = 'strmflow_chunk_reload_at';
const CHUNK_RELOAD_WINDOW_MS = 15_000;

function tryAutoReloadForStaleChunk(): boolean {
  try {
    const last = Number(window.sessionStorage.getItem(CHUNK_RELOAD_KEY) || '0');
    const now = Date.now();
    if (now - last < CHUNK_RELOAD_WINDOW_MS) {
      return false;
    }
    window.sessionStorage.setItem(CHUNK_RELOAD_KEY, String(now));
    window.location.reload();
    return true;
  } catch {
    return false;
  }
}

window.addEventListener('vite:preloadError', (event) => {
  if (tryAutoReloadForStaleChunk()) {
    event.preventDefault();
  }
});

const rootElement = document.getElementById('root');
if (rootElement) {
  ReactDOM.createRoot(rootElement).render(
    <React.StrictMode>
      <ErrorBoundary>
        <TooltipProvider>
          <ConfirmProvider>
            <App />
          </ConfirmProvider>
        </TooltipProvider>
      </ErrorBoundary>
    </React.StrictMode>
  );
}
