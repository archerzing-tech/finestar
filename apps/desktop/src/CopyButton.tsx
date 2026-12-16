import type { CSSProperties } from 'react';
import { translate, type I18nKey } from './i18n';
import type { Lang } from './types';

interface Props {
  lang: Lang;
  labelKey?: I18nKey;
  onClick: () => void;
  className?: string;
  style?: CSSProperties;
}

export default function CopyButton({ lang, labelKey = 'c.copy', onClick, className = 'btn ghost cpbtn', style }: Props) {
  const label = translate(lang, labelKey);
  return (
    <button type="button" className={className} onClick={onClick} title={label} aria-label={label} style={style}>
      <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
        <rect x="5.2" y="5.2" width="8.2" height="8.2" />
        <path d="M10.8 5.2V2.6H2.6v8.2h2.6" />
      </svg>
    </button>
  );
}
