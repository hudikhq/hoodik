import { beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { mount, flushPromises } from '@vue/test-utils'

import { store as filesStore } from '!/storage'
import { stats as adminStats } from '!/admin/files'
import { totalFilesOf, totalSizeOf, withUsageTotals } from '!/usage-totals'
import StorageStats from '../src/views/account/index/StorageStats.vue'
import StatsCard from '../src/views/admin/index/StatsCard.vue'

vi.mock('!/admin/files', () => ({
  stats: vi.fn()
}))

describe('usage totals', () => {
  it('prefers explicit totals, including zero', () => {
    expect(totalSizeOf({ total_size: 0, stats: [{ size: 9, count: 1 }] })).toBe(0)
    expect(totalFilesOf({ total_files: 0, stats: [{ size: 9, count: 4 }] })).toBe(0)
    expect(withUsageTotals({ stats: [], total_size: 12, total_files: 3 })).toEqual({
      stats: [],
      total_size: 12,
      total_files: 3
    })
  })

  it('sums stats when the server omitted the totals and ignores mime', () => {
    const body = {
      stats: [
        { mime: 'image/png', size: 4096, count: 1 },
        { mime: 'text/plain', size: 2048, count: 2 }
      ]
    }
    expect(totalSizeOf(body)).toBe(6144)
    expect(totalFilesOf(body)).toBe(3)
    expect(totalSizeOf(undefined)).toBe(0)
    expect(totalFilesOf(null)).toBe(0)
    expect(withUsageTotals({})).toEqual({ total_size: 0, total_files: 0 })
  })
})

describe('StorageStats', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  async function mountWith(body: Record<string, unknown>) {
    const storage = filesStore()
    vi.spyOn(storage, 'loadStats').mockImplementation(async () => {
      storage.stats = body as never
    })
    const wrapper = mount(StorageStats)
    await flushPromises()
    return wrapper
  }

  it('shows used space and a file count, not a per-type breakdown', async () => {
    const wrapper = await mountWith({
      stats: [{ mime: 'all', size: 6144, count: 2 }],
      total_size: 6144,
      total_files: 2,
      used_space: 7000,
      quota: 10240
    })

    expect(wrapper.text()).toContain('Total files')
    expect(wrapper.get('[data-testid="storage-total-files"]').text()).toBe('2')
    expect(wrapper.text()).toContain('6.84 KB')
    expect(wrapper.text()).toContain('10 KB')
    expect(wrapper.text()).not.toContain('By File Type')
    expect(wrapper.text()).not.toContain('image/png')
    expect(wrapper.text()).not.toContain('text/plain')
  })

  it('falls back to summing stats when totals are absent', async () => {
    const wrapper = await mountWith({
      stats: [
        { mime: 'image/png', size: 4096, count: 1 },
        { mime: 'text/plain', size: 2048, count: 1 }
      ],
      used_space: 6144
    })

    expect(wrapper.get('[data-testid="storage-total-files"]').text()).toBe('2')
    expect(wrapper.text()).toContain('6 KB')
    expect(wrapper.text()).toContain('unlimited')
    expect(wrapper.text()).not.toContain('image/png')
    expect(wrapper.text()).not.toContain('text/plain')
  })

  it('shows zero files as an empty total', async () => {
    const wrapper = await mountWith({
      stats: [],
      total_size: 0,
      total_files: 0,
      used_space: 0
    })

    expect(wrapper.get('[data-testid="storage-total-files"]').text()).toBe('0')
    expect(wrapper.text()).toContain('0 B')
  })
})

describe('StatsCard', () => {
  beforeEach(() => {
    vi.mocked(adminStats).mockReset()
  })

  it('shows instance totals without a type column', async () => {
    vi.mocked(adminStats).mockResolvedValue({
      available_space: 10240,
      stats: [
        { mime: 'image/png', size: 4096, count: 1 },
        { mime: 'text/plain', size: 2048, count: 1 }
      ],
      total_size: 6144,
      total_files: 2
    })

    const wrapper = mount(StatsCard)
    await flushPromises()

    expect(wrapper.get('[data-testid="admin-total-files"]').text()).toBe('2')
    expect(wrapper.text()).toContain('6 KB')
    expect(wrapper.text()).toContain('Total files')
    expect(wrapper.text()).not.toContain('image/png')
    expect(wrapper.text()).not.toContain('text/plain')
    expect(wrapper.text()).not.toContain('By File Type')
  })
})
