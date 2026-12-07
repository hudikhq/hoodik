export interface UsageStat {
  size?: number | null
  count?: number | null
}

export interface UsageBody {
  stats?: UsageStat[] | null
  total_size?: number | null
  total_files?: number | null
}

function sumStats(stats: UsageStat[] | null | undefined, field: 'size' | 'count'): number {
  return (stats ?? []).reduce((acc, item) => acc + (Number(item[field]) || 0), 0)
}

/** Explicit total when the server sent one, otherwise the sum of `stats[]`. */
export function totalSizeOf(body: UsageBody | null | undefined): number {
  if (!body) return 0
  if (typeof body.total_size === 'number') return body.total_size
  return sumStats(body.stats, 'size')
}

/** Explicit file count when the server sent one, otherwise the sum of `stats[]`. */
export function totalFilesOf(body: UsageBody | null | undefined): number {
  if (!body) return 0
  if (typeof body.total_files === 'number') return body.total_files
  return sumStats(body.stats, 'count')
}

export function withUsageTotals<T extends UsageBody>(
  body: T
): T & { total_size: number; total_files: number } {
  return {
    ...body,
    total_size: totalSizeOf(body),
    total_files: totalFilesOf(body)
  }
}
