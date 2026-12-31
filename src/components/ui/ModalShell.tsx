import { type ReactNode, useEffect, useId, useRef } from 'react';
import { X } from 'lucide-react';

export interface ModalShellProps {
  onClose: () => void;
  title?: ReactNode;
  subtitle?: ReactNode;
  icon?: ReactNode;
  headerExtra?: ReactNode;
  footer?: ReactNode;
  maxWidthClass?: string;
  heightClass?: string;
  maxHeightClass?: string;
  bodyClassName?: string;
  panelClassName?: string;
  headerClassName?: string;
  footerClassName?: string;
  overlayClassName?: string;
  zIndexClass?: string;
  canClose?: boolean;
  disableEscape?: boolean;
  onEscape?: () => void;
  closeButtonLabel?: string;
  showCloseButton?: boolean;
  customHeader?: ReactNode;
  ariaLabel?: string;
  children: ReactNode;
}

const openModalStack: symbol[] = [];

export function ModalShell({
  onClose,
  title,
  subtitle,
  icon,
  headerExtra,
  footer,
  maxWidthClass = 'max-w-lg',
  heightClass = '',
  maxHeightClass = 'max-h-[90vh]',
  bodyClassName = 'overflow-y-auto',
  panelClassName = '',
  headerClassName = '',
  footerClassName = '',
  overlayClassName = '',
  zIndexClass = 'z-50',
  canClose = true,
  disableEscape = false,
  onEscape,
  closeButtonLabel = 'Close',
  showCloseButton = true,
  customHeader,
  ariaLabel,
  children,
}: ModalShellProps) {
  const titleId = useId();
  const modalIdRef = useRef<symbol | null>(null);
  if (modalIdRef.current === null) modalIdRef.current = Symbol('modal');
  const mouseDownOnBackdropRef = useRef(false);
  const onCloseRef = useRef(onClose);
  const onEscapeRef = useRef(onEscape);

  useEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);

  useEffect(() => {
    onEscapeRef.current = onEscape;
  }, [onEscape]);

  // Track modal stacking order and restore focus to the triggering element on close.
  useEffect(() => {
    const id = modalIdRef.current!;
    openModalStack.push(id);
    const prevActive =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    return () => {
      const idx = openModalStack.lastIndexOf(id);
      if (idx !== -1) openModalStack.splice(idx, 1);
      prevActive?.focus?.();
    };
  }, []);

  useEffect(() => {
    if (disableEscape) return;
    const id = modalIdRef.current!;
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      if (openModalStack[openModalStack.length - 1] !== id) return;
      e.preventDefault();
      e.stopPropagation();
      if (!canClose) return;
      if (onEscapeRef.current) {
        onEscapeRef.current();
      } else {
        onCloseRef.current();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [disableEscape, canClose]);

  const hasStandardHeader =
    !customHeader && (title != null || subtitle != null || icon != null || headerExtra != null || showCloseButton);

  return (
    <div
      className={`fixed inset-0 ${zIndexClass} flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm ${overlayClassName}`}
      onContextMenu={(e) => e.preventDefault()}
      onWheel={(e) => e.stopPropagation()}
      onMouseDown={(e) => {
        mouseDownOnBackdropRef.current = e.target === e.currentTarget;
      }}
      onClick={(e) => {
        const shouldClose =
          canClose && e.target === e.currentTarget && mouseDownOnBackdropRef.current;
        mouseDownOnBackdropRef.current = false;
        if (shouldClose) {
          onClose();
        }
      }}
      role="dialog"
      aria-modal="true"
      aria-labelledby={title != null ? titleId : undefined}
      aria-label={title == null ? ariaLabel : undefined}
    >
      <div
        className={`arcus-animate-in flex w-full ${maxWidthClass} ${heightClass} ${maxHeightClass} flex-col overflow-hidden rounded-none border border-white/12 bg-[#161B26] shadow-2xl ${panelClassName}`}
        onClick={(e) => e.stopPropagation()}
      >
        {customHeader ??
          (hasStandardHeader && (
            <div
              className={`flex shrink-0 items-center justify-between gap-2.5 border-b border-white/[0.07] px-4 py-2.5 ${headerClassName}`}
            >
              <div className="flex min-w-0 items-center gap-2.5">
                {icon && <div className="shrink-0">{icon}</div>}
                {(title != null || subtitle != null) && (
                  <div className="min-w-0">
                    {title != null && (
                      <h2
                        id={titleId}
                        className="truncate text-[13px] font-semibold leading-snug text-slate-100"
                      >
                        {title}
                      </h2>
                    )}
                    {subtitle != null && (
                      <p className="mt-0.5 truncate text-[11px] text-slate-400">
                        {subtitle}
                      </p>
                    )}
                  </div>
                )}
              </div>
              <div className="flex shrink-0 items-center gap-2">
                {headerExtra}
                {showCloseButton && (
                  <button
                    type="button"
                    disabled={!canClose}
                    onClick={onClose}
                    className="rounded-none p-1 text-slate-400 transition-colors hover:bg-white/6 hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
                    aria-label={closeButtonLabel}
                  >
                    <X className="h-4 w-4" />
                  </button>
                )}
              </div>
            </div>
          ))}

        <div className={`min-h-0 flex-1 ${bodyClassName}`}>{children}</div>

        {footer != null && (
          <div
            className={`flex shrink-0 items-center justify-end gap-2 border-t border-white/[0.07] bg-[#131722]/70 px-4 py-2.5 ${footerClassName}`}
          >
            {footer}
          </div>
        )}
      </div>
    </div>
  );
}
