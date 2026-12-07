import type { LidarImportRefusal, LidarImportRefusalReason } from '../../generated/contracts'
import { t } from '../../i18n'
import { locale } from '../settings/state'
import { failureOf } from '../../failures/ipc-failure'
import { reportFailure } from '../../failures/report'
import { formatByteSize } from '../../utils/format'

/**
 * The one mapper from a Data library failure to what users read (canopi-bkbh).
 *
 * An Import or Retry refusal (`LidarImportRefusal`) is named by its kind in
 * the interface language; anything else (an `Internal` refusal, a failed
 * command, a malformed read) reads as the generic message. The English detail
 * goes to diagnostics only, never on screen. Job failures stored on a row are
 * never shown: the row reads Import failed or Calculation failed.
 */

type Reason = LidarImportRefusalReason
type Kind = Reason['kind']

const BYTES_PER_MIB = 1024 * 1024

const REFUSAL_COPY = {
  TooManyFiles: (reason) => t('canvas.lidar.failure.tooManyFiles', { limit: reason.limit }),
  SourceTooLarge: (reason) => t('canvas.lidar.failure.sourceTooLarge', { file: reason.file, size: formatByteSize(reason.limit_mib * BYTES_PER_MIB, locale.value) }),
  ImportTooLarge: (reason) => t('canvas.lidar.failure.importTooLarge', { size: formatByteSize(reason.limit_mib * BYTES_PER_MIB, locale.value) }),
  SourceMissing: (reason) => t('canvas.lidar.failure.sourceMissing', { file: reason.file }),
  Unreadable: (reason) => t('canvas.lidar.failure.unreadable', { file: reason.file }),
  NotGeotiff: (reason) => t('canvas.lidar.failure.notGeotiff', { file: reason.file }),
  NoCrs: (reason) => t('canvas.lidar.failure.noCrs', { file: reason.file }),
  // A system the file spells out key by key has no code to name.
  UnsupportedCrs: (reason) => reason.crs
    ? t('canvas.lidar.failure.unsupportedCrs', { file: reason.file, crs: reason.crs })
    : t('canvas.lidar.failure.unsupportedCrsUnnamed', { file: reason.file }),
  JobRunning: () => t('canvas.lidar.failure.jobRunning'),
  LibraryUnavailable: () => t('canvas.lidar.failure.libraryUnavailable'),
  Internal: () => t('canvas.lidar.failure.generic'),
} satisfies { [K in Kind]: (reason: Extract<Reason, { kind: K }>) => string }

function isRefusal(error: unknown): error is LidarImportRefusal {
  if (typeof error !== 'object' || error === null) return false
  const { reason, detail } = error as { reason?: unknown, detail?: unknown }
  return typeof detail === 'string'
    && typeof reason === 'object' && reason !== null
    && typeof (reason as { kind?: unknown }).kind === 'string'
    && Object.prototype.hasOwnProperty.call(REFUSAL_COPY, (reason as { kind: string }).kind)
}

/**
 * What users read for a failed Data library action or read, in the interface
 * language; the failure's own text is kept for diagnostics unless `record` is
 * false (a repeat the caller already recorded, so it cannot fill the ring). The
 * caller shows the message inline, so the entry is marked surfaced. A failed
 * command's settlement already has the transport's entry, which is the one marked.
 */
function webLibraryErrorMessage(error: unknown): { readonly code: string; readonly message: string } | null {
  if (typeof error !== 'object' || error === null) return null
  const { code, limit } = error as { code?: unknown; limit?: unknown }
  if (code === 'over_web_limit') {
    const limitBytes = typeof limit === 'number' && Number.isFinite(limit) && limit > 0 ? limit : 100 * BYTES_PER_MIB
    return { code, message: t('canvas.lidar.failure.importTooLarge', { size: formatByteSize(limitBytes, locale.value) }) }
  }
  if (code === 'quota_refused' || code === 'library_held_elsewhere' || code === 'library_storage_unavailable') {
    return { code, message: t('canvas.lidar.failure.libraryUnavailable') }
  }
  return null
}

export function lidarFailureMessage(error: unknown, record = true): string {
  if (isRefusal(error)) {
    if (record) reportFailure(`${error.reason.kind}: ${error.detail}`, { shown: 'inline', source: 'lidar-library', level: 'warning' })
    return (REFUSAL_COPY[error.reason.kind] as (reason: Reason) => string)(error.reason)
  }
  const webError = webLibraryErrorMessage(error)
  if (webError) {
    const detail = error instanceof Error ? error.message : webError.code
    if (record) reportFailure(`${webError.code}: ${detail}`, { shown: 'inline', source: 'lidar-library', level: 'warning' })
    return webError.message
  }
  // A settlement (a failed command) keeps the one entry the transport gave it, now marked surfaced.
  if (failureOf(error)) {
    if (record) reportFailure(error, { shown: 'inline', level: 'error' })
    return t('canvas.lidar.failure.generic')
  }
  const detail = error instanceof Error ? error.message : typeof error === 'string' ? error : JSON.stringify(error) ?? String(error)
  if (record) reportFailure(detail, { shown: 'inline', source: 'lidar-library', level: 'error' })
  return t('canvas.lidar.failure.generic')
}
