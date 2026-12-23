import { useEffect, useRef, type ReactNode } from 'react';
import { translate } from './i18n';
import type { Lang } from './types';

export interface DialogAction {
  label: string;
  kind?: 'ghost' | 'amber' | 'err';
  disabled?: boolean;
  onClick: () => void;
}

interface Props {
  lang: Lang;
  title: string;
  body: string;
  actions: DialogAction[];
  onClose: () => void;
  children?: ReactNode;
}

export default function ConfirmDialog({ lang, title, body, actions, onClose, children }: Props) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        onClose();
        return;
      }
      if (e.key !== 'Tab' || !ref.current) return;
      const items = Array.from(ref.current.querySelectorAll<HTMLElement>('button:not(:disabled)'));
      if (items.length === 0) return;
      const first = items[0];
      const last = items[items.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener('keydown', onKey);
    ref.current?.querySelector<HTMLElement>('button')?.focus();
    return () => document.removeEventListener('keydown', onKey);
  }, [onClose]);

  return (
    <div
      className="dlg-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="dlg" role="dialog" aria-modal="true" aria-label={title} ref={ref}>
        <div className="dlg-head">
          <h3>{title}</h3>
          <button type="button" className="copyic" onClick={onClose} aria-label={translate(lang, 'c.cancel')}>
            <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
              <path d="M3.5 3.5l9 9M12.5 3.5l-9 9" />
            </svg>
          </button>
        </div>
        <p className="dlg-body">{body}</p>
        {children}
        <div className="dlg-acts">
          {actions.map((a, i) => (
            <button
              key={`${a.label}-${i}`}
              type="button"
              className={`btn ${a.kind ?? 'ghost'}`}
              disabled={a.disabled}
              onClick={a.onClick}
            >
              {a.label}
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}
