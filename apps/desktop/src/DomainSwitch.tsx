import { translate } from './i18n';
import type { Domain, Lang } from './types';

interface Props {
  value: Domain;
  onChange: (next: Domain) => void;
  lang: Lang;
}

export default function DomainSwitch({ value, onChange, lang }: Props) {
  const t = (key: 'domain.lang' | 'domain.view') => translate(lang, key);
  return (
    <div className="domain-seg" role="tablist" data-domain={value}>
      <span className="domain-thumb" aria-hidden="true" />
      <button
        type="button"
        role="tab"
        aria-selected={value === 'lang'}
        className={value === 'lang' ? 'on' : ''}
        onClick={() => onChange('lang')}
      >
        <svg width="13" height="13" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
          <path d="M3 4.8h14v8.8H9.2L5 16.4v-2.8H3z" />
          <path d="M6.6 8.3h6.8M6.6 11h4.2" />
        </svg>
        {t('domain.lang')}
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={value === 'view'}
        className={value === 'view' ? 'on' : ''}
        onClick={() => onChange('view')}
      >
        <svg width="13" height="13" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
          <rect x="2.4" y="4.4" width="15.2" height="11.2" />
          <path d="M8.1 7.3l4.6 2.7-4.6 2.7z" fill="currentColor" stroke="none" />
        </svg>
        {t('domain.view')}
      </button>
    </div>
  );
}
