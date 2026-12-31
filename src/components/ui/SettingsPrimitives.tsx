import { type ReactNode, useEffect, useState } from 'react';
import { Loader2 } from 'lucide-react';

export interface SectionCardProps {
  title?: ReactNode;
  description?: ReactNode;
  icon?: ReactNode;
  headerAction?: ReactNode;
  className?: string;
  children: ReactNode;
}

export function SectionCard({
  title,
  description,
  icon,
  headerAction,
  className = '',
  children,
}: SectionCardProps) {
  const hasHeader =
    title != null || description != null || icon != null || headerAction != null;

  return (
    <section
      className={`space-y-2.5 rounded-none border border-white/[0.08] bg-[#161B26] p-3.5 ${className}`}
    >
      {hasHeader && (
        <div className="flex flex-wrap items-start justify-between gap-2.5">
          <div className="min-w-0">
            {(title != null || icon != null) && (
              <div className="flex items-center gap-2">
                {icon && <span className="shrink-0 text-slate-400">{icon}</span>}
                {title != null && (
                  <h2 className="text-[13px] font-semibold text-slate-100">{title}</h2>
                )}
              </div>
            )}
            {description != null && (
              <p className="mt-0.5 text-[11px] text-slate-400">{description}</p>
            )}
          </div>
          {headerAction != null && (
            <div className="flex shrink-0 items-center gap-2">{headerAction}</div>
          )}
        </div>
      )}
      {children}
    </section>
  );
}

export interface ToggleSwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  ariaLabel?: string;
  id?: string;
  className?: string;
}

export function ToggleSwitch({
  checked,
  onChange,
  disabled = false,
  ariaLabel,
  id,
  className = '',
}: ToggleSwitchProps) {
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex h-5 w-9 shrink-0 cursor-pointer items-center rounded-none border transition-colors focus:outline-none focus-visible:border-[#06C8C8] disabled:cursor-not-allowed disabled:opacity-40 ${
        checked
          ? 'border-[#06C8C8] bg-[#06C8C8]/25'
          : 'border-white/12 bg-[#0E1015] hover:border-white/25'
      } ${className}`}
    >
      <span
        aria-hidden="true"
        className={`pointer-events-none block h-3 w-3 rounded-none transition-transform ${
          checked
            ? 'translate-x-[18px] bg-[#06C8C8]'
            : 'translate-x-[3px] bg-slate-400'
        }`}
      />
    </button>
  );
}

export interface SettingRowProps {
  label: ReactNode;
  description?: ReactNode;
  htmlFor?: string;
  children: ReactNode;
  className?: string;
}

export function SettingRow({
  label,
  description,
  htmlFor,
  children,
  className = '',
}: SettingRowProps) {
  const LabelTag = htmlFor ? 'label' : 'div';

  return (
    <div className={`flex items-center justify-between gap-3 py-0.5 ${className}`}>
      <div className="min-w-0">
        <LabelTag
          {...(htmlFor ? { htmlFor } : {})}
          className={`block text-[12px] text-slate-200 ${htmlFor ? 'cursor-pointer' : ''}`}
        >
          {label}
        </LabelTag>
        {description != null && (
          <p className="mt-0.5 text-[11px] text-slate-400">{description}</p>
        )}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}

export interface InlineConfirmActionsProps {
  label: ReactNode;
  confirmLabel?: ReactNode;
  cancelLabel?: ReactNode;
  onConfirm: () => void | Promise<void>;
  disabled?: boolean;
  busy?: boolean;
  busyLabel?: ReactNode;
  icon?: ReactNode;
  buttonClassName?: string;
  confirmClassName?: string;
  confirmPrompt?: ReactNode;
}

export function InlineConfirmActions({
  label,
  confirmLabel = 'Confirm',
  cancelLabel = 'Cancel',
  onConfirm,
  disabled = false,
  busy = false,
  busyLabel,
  icon,
  buttonClassName = 'border-rose-500/30 bg-rose-500/10 text-rose-300 hover:bg-rose-500/20',
  confirmClassName = 'border-rose-500/40 bg-rose-500/20 text-rose-200 hover:bg-rose-500/30',
  confirmPrompt,
}: InlineConfirmActionsProps) {
  const [confirming, setConfirming] = useState(false);

  useEffect(() => {
    if (!confirming) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented || busy) return;
      e.preventDefault();
      e.stopPropagation();
      setConfirming(false);
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [confirming, busy]);

  if (!confirming) {
    return (
      <button
        type="button"
        disabled={disabled || busy}
        onClick={() => setConfirming(true)}
        className={`inline-flex items-center gap-1.5 rounded-none border px-2.5 py-1 text-[12px] font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${buttonClassName}`}
      >
        {icon}
        {label}
      </button>
    );
  }

  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {confirmPrompt != null && (
        <span className="text-[11px] text-slate-300">{confirmPrompt}</span>
      )}
      <button
        type="button"
        disabled={disabled || busy}
        onClick={async () => {
          await onConfirm();
          setConfirming(false);
        }}
        className={`inline-flex items-center gap-1.5 rounded-none border px-2.5 py-1 text-[12px] font-semibold transition-colors disabled:cursor-not-allowed disabled:opacity-50 ${confirmClassName}`}
      >
        {busy && <Loader2 className="h-3 w-3 animate-spin" />}
        {busy && busyLabel != null ? busyLabel : confirmLabel}
      </button>
      <button
        type="button"
        disabled={busy}
        onClick={() => setConfirming(false)}
        className="rounded-none border border-white/12 bg-[#1A202E] px-2.5 py-1 text-[12px] text-slate-300 transition-colors hover:text-white disabled:cursor-not-allowed disabled:opacity-50"
      >
        {cancelLabel}
      </button>
    </div>
  );
}
