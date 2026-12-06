import Api from '!/api'
import { withUsageTotals } from '!/usage-totals'
import type { Paginated } from 'types'
import type { Response, Search, Update, User } from 'types/admin/users'

/**
 * Update user information
 */
export async function update(id: string, update: Update): Promise<Response> {
  const response = await Api.put<Update, Response>(`/api/admin/users/${id}`, undefined, update)

  if (!response.body) {
    throw new Error('Failed to update user')
  }

  return withUsageTotals(response.body)
}

/**
 * Get single usee, its object and stats
 */
export async function get(id: string): Promise<Response> {
  const response = await Api.get<Response>(`/api/admin/users/${id}`)

  if (!response.body) {
    throw new Error('Failed to get user')
  }

  return withUsageTotals(response.body)
}

/**
 * Disable users two factor
 */
export async function disableTfa(id: string): Promise<Response> {
  await Api.post<undefined, undefined>(`/api/admin/users/${id}/remove-tfa`)

  return get(id)
}

/**
 * Mark the users email as verified on their behalf
 */
export async function verifyEmail(id: string): Promise<Response> {
  await Api.post<undefined, undefined>(`/api/admin/users/${id}/verify-email`)

  return get(id)
}

/**
 * Delete the user and all of its files
 */
export async function remove(id: string): Promise<void> {
  await Api.delete<undefined>(`/api/admin/users/${id}`)
}

/**
 * Get paginated array of users currently registered in the app
 */
export async function index(search: Search): Promise<Paginated<User>> {
  const response = await Api.get<Paginated<User>>(`/api/admin/users`, search)

  if (!response.body) {
    throw new Error('Failed to get users')
  }

  return response.body
}
