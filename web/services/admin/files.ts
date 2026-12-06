import Api from '!/api'
import { withUsageTotals } from '!/usage-totals'
import type { Response } from 'types/admin/files'

/**
 * Instance storage totals and available space. Per-type rows are ignored.
 */
export async function stats(): Promise<Response> {
  const response = await Api.get<Response>(`/api/admin/files`)

  if (!response.body) {
    throw new Error('Failed to get file stats')
  }

  return withUsageTotals(response.body)
}
