import { useCallback, useRef, useState } from 'react';
import { createPortal } from 'react-dom';

interface TooltipProps {
  title?: string;
  body: string;
  children: React.ReactNode;
  className?: string;
}

/**
 * Lightweight portal tooltip that never clips inside overflow:hidden containers
 * and auto-positions above/below the hovered element within the viewport.
 */
export function Tooltip({ title, body, children, className }: TooltipProps) {
  const triggerRef = useRef<HTMLSpanElement | null>(null);
  const [pos, setPos] = useState<{ x: number; y: number; above: boolean } | null>(null);

  const show = useCallback(() => {
    const el = triggerRef.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    const above = r.top > 110;
    const x = Math.max(130, Math.min(window.innerWidth - 130, r.left + r.width / 2));
    const y = above ? r.top - 8 : r.bottom + 8;
    setPos({ x, y, above });
  }, []);

  const hide = useCallback(() => setPos(null), []);

  return (
    <>
      <span
        ref={triggerRef}
        className={className ? `tip-trigger ${className}` : 'tip-trigger'}
        onMouseEnter={show}
        onMouseLeave={hide}
        onFocus={show}
        onBlur={hide}
      >
        {children}
      </span>
      {pos &&
        createPortal(
          <div
            className={`floating-tip ${pos.above ? 'is-above' : 'is-below'}`}
            style={{ left: pos.x, top: pos.y }}
            role="tooltip"
          >
            {title && <div className="floating-tip-title">{title}</div>}
            <div className="floating-tip-body">{body}</div>
          </div>,
          document.body,
        )}
    </>
  );
}
