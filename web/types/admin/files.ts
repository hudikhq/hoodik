export interface Stats {
  mime: string
  size: number
  count: number
}

export interface Response {
  available_space: number
  stats: Stats[]
  /** Present on current servers. Older servers omit it; sum `stats[]` instead. */
  total_size?: number
  /** Present on current servers. Older servers omit it; sum `stats[]` instead. */
  total_files?: number
}
