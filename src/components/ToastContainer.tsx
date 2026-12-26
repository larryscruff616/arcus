import { CheckCircle2, Info, AlertTriangle, X } from 'lucide-react';
import { useArcus } from '../store/ArcusStore';

export function ToastContainer() {
  const { toasts, dismissToast } = useArcus();
  if (toasts.length === 0) return null;

  return (
    <div className="pointer-events-none fixed right-5 bottom-5 z-50 flex flex-col gap-2">
      {toasts.map((toast) => {
        const Icon =
          toast.tone === 'success'
            ? CheckCircle2
            : toast.tone === 'warning'
            ? AlertTriangle
            : Info;
        const accent =
          toast.tone === 'success'
            ? 'text-[#06C8C8]'
            : toast.tone === 'warning'
            ? 'text-amber-400'
            : 'text-sky-400';

        return (
          <div
            key={toast.id}
            className="arcus-animate-in pointer-events-auto flex w-80 items-start gap-3 rounded-xl border border-white/10 bg-[#161B26]/95 px-3.5 py-3 shadow-2xl backdrop-blur"
          >
            <Icon className={`mt-0.5 h-4 w-4 shrink-0 ${accent}`} />
            <div className="min-w-0 flex-1">
              <p className="text-xs font-semibold text-slate-100">{toast.title}</p>
              {toast.description && (
                <p className="mt-0.5 truncate text-[11px] text-slate-400">{toast.description}</p>
              )}
            </div>
            <button
              type="button"
              onClick={() => dismissToast(toast.id)}
              className="rounded p-0.5 text-slate-500 transition-colors hover:text-slate-200"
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
