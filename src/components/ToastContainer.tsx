import { AlertCircle, CheckCircle2, Info, X } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';

export function ToastContainer() {
  const { toasts, dismissToast } = useArcus();
  if (toasts.length === 0) return null;

  return (
    <div className="pointer-events-none fixed right-5 bottom-5 z-[80] flex flex-col gap-2">
      {toasts.map((toast) => {
        const icon =
          toast.tone === 'success' ? (
            <CheckCircle2 className="h-4 w-4 shrink-0 text-[#06C8C8]" />
          ) : toast.tone === 'error' ? (
            <AlertCircle className="h-4 w-4 shrink-0 text-rose-400" />
          ) : toast.tone === 'warning' ? (
            <AlertCircle className="h-4 w-4 shrink-0 text-amber-400" />
          ) : (
            <Info className="h-4 w-4 shrink-0 text-sky-400" />
          );

        return (
          <div
            key={toast.id}
            role={toast.tone === 'error' ? 'alert' : 'status'}
            className="arcus-animate-in pointer-events-auto flex w-80 items-start gap-2.5 rounded-none border border-white/12 bg-[#161B26]/95 p-3.5 shadow-2xl backdrop-blur"
          >
            {icon}
            <div className="min-w-0 flex-1">
              <p className="text-xs font-medium leading-relaxed text-slate-100">
                {toast.message}
              </p>
            </div>
            <button
              type="button"
              onClick={() => dismissToast(toast.id)}
              className="rounded-none p-0.5 text-slate-500 hover:bg-white/5 hover:text-slate-200"
              aria-label="Dismiss notification"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
