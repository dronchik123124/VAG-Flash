import { commands, inTauri, unwrap, type Locale } from '#lib/ipc/index.ts';
import { m } from '#lib/paraglide/messages.js';
import { locales, setLocale } from '#lib/paraglide/runtime.js';
import { localeFromTag } from '#lib/locale.ts';
import { formatBytes } from '#lib/drives/bytes.ts';

function isLocale(value: unknown): value is Locale {
  return locales.includes(value as Locale);
}

class I18nState {
  // In Tauri, <html lang> is set from settings before the first paint; in a plain browser fall back to the browser language.
  current = $state<Locale>(
    inTauri && isLocale(document.documentElement.lang)
      ? document.documentElement.lang
      : localeFromTag(navigator.language)
  );

  constructor() {
    this.apply(this.current);
  }

  async sync(): Promise<void> {
    if (!inTauri) return;
    this.apply(await commands.getLocale());
  }

  async set(locale: Locale): Promise<void> {
    this.apply(locale);
    if (inTauri) unwrap(await commands.setLocale(locale));
  }

  private apply(locale: Locale): void {
    // No reload: the root layout re-renders the page when `current` changes.
    void setLocale(locale, { reload: false });
    document.documentElement.lang = locale;
    this.current = locale;
  }
}

export const i18n = new I18nState();

type MessageFn = (inputs?: Record<string, string>) => string;

/** Renders `error.<code>` from the message files; unknown codes fall back to a generic message. */
export function errorMessage(code: string, params: Partial<Record<string, string>> = {}): string {
  const messages = m as unknown as Record<string, MessageFn | undefined>;
  const message = messages[`error.${code}`] ?? m['error.unknown'];
  // The backend sends sizes as `<name>_bytes`; messages use `{name}`.
  const inputs: Record<string, string> = {};
  for (const [key, value] of Object.entries(params)) {
    if (value === undefined) continue;
    inputs[key] = value;
    const bytes = Number(value);
    if (key.endsWith('_bytes') && Number.isFinite(bytes)) {
      inputs[key.slice(0, -'_bytes'.length)] = formatBytes(bytes, i18n.current);
    }
  }
  return message(inputs);
}
