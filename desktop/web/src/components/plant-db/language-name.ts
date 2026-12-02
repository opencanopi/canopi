/** The interface language's own name ("English", "français"), or its code without Intl support. */
export function interfaceLanguageName(locale: string): string {
  try {
    return new Intl.DisplayNames([locale], { type: 'language' }).of(locale) ?? locale
  } catch { // Intl.DisplayNames unsupported for locale; fall back to raw tag.
    return locale
  }
}
