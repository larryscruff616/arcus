import { Component, StrictMode, type ErrorInfo, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import App from './App';
import './index.css';

interface ErrorBoundaryState {
  hasError: boolean;
  message: string;
}

class ErrorBoundary extends Component<{ children: ReactNode }, ErrorBoundaryState> {
  state: ErrorBoundaryState = { hasError: false, message: '' };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return {
      hasError: true,
      message: error?.message || 'An unexpected rendering error occurred.',
    };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('Arcus render error:', error, info.componentStack);
  }

  render() {
    if (this.state.hasError) {
      return (
        <div
          className="flex h-screen w-screen flex-col items-center justify-center p-6 text-slate-100"
          style={{ backgroundColor: '#0E1015', borderRadius: 0 }}
        >
          <div
            className="w-full max-w-lg border p-6"
            style={{
              backgroundColor: '#161B26',
              borderColor: 'rgba(255, 255, 255, 0.11)',
              borderRadius: 0,
            }}
          >
            <h1 className="text-lg font-semibold tracking-tight text-white">
              Something went wrong
            </h1>
            <p className="mt-2 break-words text-sm text-slate-300">
              {this.state.message}
            </p>
            <button
              type="button"
              onClick={() => window.location.reload()}
              className="mt-5 cursor-pointer border px-4 py-2 text-sm font-medium text-[#0E1015] transition-colors"
              style={{
                backgroundColor: '#06C8C8',
                borderColor: '#06C8C8',
                borderRadius: 0,
              }}
            >
              Reload
            </button>
          </div>
        </div>
      );
    }

    return this.props.children;
  }
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ErrorBoundary>
      <App />
    </ErrorBoundary>
  </StrictMode>,
);
