import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from 'react';
import { createPortal } from 'react-dom';

export type { CollectionPickerItem } from '../CollectionPicker';

export function FallbackImg({
  src,
  alt,
  className,
  fallback,
}: {
  src?: string | null;
  alt: string;
  className?: string;
  fallback: ReactNode;
}) {
  const [failedSrc, setFailedSrc] = useState<string | null>(null);
  if (!src || failedSrc === src) {
    return <>{fallback}</>;
  }
  return (
    <img
      src={src}
      alt={alt}
      className={className}
      onError={() => setFailedSrc(src)}
    />
  );
}

interface PortalDropdownProps {
  anchorRef: RefObject<HTMLElement | null>;
  open: boolean;
  onClose: () => void;
  children: ReactNode;
  maxHeight?: number;
}

export function PortalDropdown({
  anchorRef,
  open,
  onClose,
  children,
  maxHeight = 360,
}: PortalDropdownProps) {
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const [coords, setCoords] = useState<{ left: number; top: number; width: number } | null>(null);

  useLayoutEffect(() => {
    if (!open) {
      setCoords(null);
      return;
    }

    const updatePosition = () => {
      const anchor = anchorRef.current;
      if (!anchor) return;
      const rect = anchor.getBoundingClientRect();
      const pad = 8;
      const gap = 6;
      const vw = window.innerWidth;
      const vh = window.innerHeight;

      const width = Math.min(Math.max(rect.width, 220), vw - pad * 2);
      let left = rect.left;
      if (left + width > vw - pad) left = vw - pad - width;
      if (left < pad) left = pad;

      const measuredHeight = popoverRef.current?.offsetHeight || 0;
      const estimatedHeight = measuredHeight > 0 ? Math.min(measuredHeight, maxHeight) : maxHeight;
      const spaceBelow = vh - rect.bottom - gap - pad;
      const spaceAbove = rect.top - gap - pad;

      let top: number;
      if (spaceBelow < estimatedHeight && spaceAbove > spaceBelow) {
        top = rect.top - gap - estimatedHeight;
      } else {
        top = rect.bottom + gap;
      }
      if (top + estimatedHeight > vh - pad) {
        top = Math.max(pad, vh - pad - estimatedHeight);
      }
      if (top < pad) {
        top = pad;
      }

      setCoords({ left, top, width });
    };

    updatePosition();
    const raf = requestAnimationFrame(updatePosition);
    window.addEventListener('resize', updatePosition);
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener('resize', updatePosition);
    };
  }, [open, anchorRef, maxHeight]);

  useEffect(() => {
    if (!open) return;

    const onMouseDown = (e: MouseEvent) => {
      const target = e.target as Node;
      if (anchorRef.current?.contains(target)) return;
      if (popoverRef.current?.contains(target)) return;
      onCloseRef.current();
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onCloseRef.current();
      }
    };

    const onScroll = (e: Event) => {
      const target = e.target;
      if (popoverRef.current && target instanceof Node && popoverRef.current.contains(target)) {
        return;
      }
      onCloseRef.current();
    };

    document.addEventListener('mousedown', onMouseDown);
    window.addEventListener('keydown', onKeyDown, true);
    document.addEventListener('scroll', onScroll, true);
    return () => {
      document.removeEventListener('mousedown', onMouseDown);
      window.removeEventListener('keydown', onKeyDown, true);
      document.removeEventListener('scroll', onScroll, true);
    };
  }, [open, anchorRef]);

  if (!open) return null;

  return createPortal(
    <div
      ref={popoverRef}
      data-portal-dropdown="true"
      className="fixed z-[70] rounded-none"
      style={
        coords
          ? { left: coords.left, top: coords.top, width: coords.width, maxHeight }
          : { left: -9999, top: -9999, visibility: 'hidden', maxHeight }
      }
    >
      {children}
    </div>,
    document.body
  );
}
