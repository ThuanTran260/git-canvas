import { Component, ReactNode, StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import App from './App';
import './styles/github-dark.css';
import { notifyTauriReady } from './utils/api';

/** Last-resort screen so a render crash never leaves a blank window. */
class ErrorBoundary extends Component<{ children: ReactNode }, { message: string | null }> {
  state: { message: string | null } = { message: null };

  static getDerivedStateFromError(error: unknown) {
    return { message: error instanceof Error ? error.message : String(error) };
  }

  render() {
    if (this.state.message === null) {
      return this.props.children;
    }
    return (
      <main className="app-shell">
        <div className="alert alert-error" role="alert">
          <strong>Giao diện gặp lỗi không mong muốn.</strong>
          <p>{this.state.message}</p>
          <button type="button" className="btn btn-sm" onClick={() => window.location.reload()}>
            Tải lại ứng dụng
          </button>
        </div>
      </main>
    );
  }
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </StrictMode>
);

requestAnimationFrame(() => {
  void notifyTauriReady();
});
