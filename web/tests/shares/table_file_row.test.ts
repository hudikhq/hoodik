import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { mount } from '@vue/test-utils'

import TableFileRow from '../../src/views/files/index-view/TableFileRow.vue'
import { SHARED_WITH_ME_DIR_ID } from '../../services/storage'
import { store as uploadStore } from '../../services/storage/upload'
import { isPreviewable } from '../../services/preview'
import type { AppFile, UploadAppFile } from '../../types'

const routerPush = vi.fn()
vi.mock('vue-router', () => ({
  useRouter: () => ({ push: routerPush })
}))

const OWNER_ID = 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'

const SIZES = {
  checkbox: 'pl-2 pt-3 w-10 shrink-0',
  name: 'flex-1 p-2 pt-3 min-w-0 flex',
  size: 'hidden p-2 pt-3 md:block w-28 shrink-0',
  type: 'hidden p-2 pt-3 xl:block w-24 shrink-0',
  modifiedAt: 'hidden p-2 pt-3 sm:block w-52 shrink-0',
  buttons: 'w-10 p-2 shrink-0'
}

function baseFile(overrides: Partial<AppFile> = {}): AppFile {
  return {
    id: '11111111-1111-1111-1111-111111111111',
    user_id: OWNER_ID,
    is_owner: true,
    name: 'doc.pdf',
    name_hash: '',
    mime: 'application/pdf',
    chunks: 0,
    file_id: null,
    file_modified_at: 0,
    created_at: 0,
    finished_upload_at: 1_700_000_000,
    is_new: false,
    editable: false,
    active_version: 1,
    encrypted_key: '',
    encrypted_name: '',
    cipher: 'aegis128l',
    ...overrides
  } as unknown as AppFile
}

function mountRow(file: AppFile): ReturnType<typeof mount> {
  return mount(TableFileRow, {
    props: { file, checkedIds: new Set<string>(), sizes: SIZES }
  })
}

beforeEach(() => {
  setActivePinia(createPinia())
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('TableFileRow: shared-out hint', () => {
  it('renders the share badge when the owner has shared the row out', () => {
    const wrapper = mountRow(baseFile({ shared_with_count: 2 }))
    const badge = wrapper.find('[data-testid="shared-out-badge"]')
    expect(badge.exists()).toBe(true)
    expect(badge.attributes('title')).toContain('2')
  })

  it('uses the singular phrasing for one recipient', () => {
    const wrapper = mountRow(baseFile({ shared_with_count: 1 }))
    const badge = wrapper.find('[data-testid="shared-out-badge"]')
    expect(badge.attributes('title')).toContain('1 other account')
  })

  it('omits the badge when the owner has shared with nobody', () => {
    const wrapper = mountRow(baseFile({ shared_with_count: 0 }))
    expect(wrapper.find('[data-testid="shared-out-badge"]').exists()).toBe(false)
  })

  it('omits the badge on non-owner rows even when the count is set', () => {
    // Incoming-share rows surface an "owned by" badge — the owner-side
    // share count would be misleading on them.
    const wrapper = mountRow(
      baseFile({ is_owner: false, shared_with_count: 5, share_role: 'reader' })
    )
    expect(wrapper.find('[data-testid="shared-out-badge"]').exists()).toBe(false)
  })
})

describe('TableFileRow: synthetic shared-with-me row', () => {
  it('renders no checkbox on the synthetic root', () => {
    const wrapper = mountRow(
      baseFile({ id: SHARED_WITH_ME_DIR_ID, mime: 'dir', name: 'Shared with me' })
    )
    expect(wrapper.find('input[type="checkbox"]').exists()).toBe(false)
  })

  it('clicking the row name does not emit select-one on the synthetic row', async () => {
    const wrapper = mountRow(
      baseFile({ id: SHARED_WITH_ME_DIR_ID, mime: 'dir', name: 'Shared with me' })
    )
    // First click in the row's single-click handler would normally toggle
    // selection. The synthetic id short-circuits before the emit.
    await wrapper.find('button').trigger('click')
    expect(wrapper.emitted('select-one')).toBeFalsy()
  })

  it('regular rows still render an enabled checkbox', () => {
    const wrapper = mountRow(baseFile())
    const checkbox = wrapper.find('input[type="checkbox"]')
    expect(checkbox.exists()).toBe(true)
    expect((checkbox.element as HTMLInputElement).disabled).toBe(false)
  })
})

describe('TableFileRow: plain click selection', () => {
  const OTHER_ID = '22222222-2222-2222-2222-222222222222'

  const clickRow = async (checkedIds: Set<string>) => {
    const file = baseFile()
    const wrapper = mount(TableFileRow, { props: { file, checkedIds, sizes: SIZES } })
    await wrapper.find('button[data-row-nav]').trigger('click')
    return wrapper
  }

  it('selects an unselected row on its own', async () => {
    const wrapper = await clickRow(new Set([OTHER_ID]))
    expect(wrapper.emitted('deselect-all')).toHaveLength(1)
    expect(wrapper.emitted('select-one')).toEqual([[true, baseFile()]])
  })

  it('keeps a row selected when it was one of several', async () => {
    const wrapper = await clickRow(new Set([baseFile().id, OTHER_ID]))
    expect(wrapper.emitted('deselect-all')).toHaveLength(1)
    expect(wrapper.emitted('select-one')).toEqual([[true, baseFile()]])
  })

  it('clears the selection when the row was the only one selected', async () => {
    const wrapper = await clickRow(new Set([baseFile().id]))
    expect(wrapper.emitted('deselect-all')).toHaveLength(1)
    expect(wrapper.emitted('select-one')).toBeFalsy()
  })
})

describe('isPreviewable: shared image without decrypted thumbnail', () => {
  // A shared image row arrives without a decrypted
  // thumbnail (the encrypted_thumbnail isn't always shipped to
  // recipients), but the file-preview view can render directly from
  // chunks. The previewable check must not block routing on thumbnail
  // presence for image and video mime types.
  it('accepts a shared image even when thumbnail is undefined', () => {
    const file = baseFile({
      is_owner: false,
      mime: 'image/png',
      size: 12_345,
      thumbnail: undefined,
      share_role: 'reader'
    })
    expect(isPreviewable(file)).toBe(true)
  })

  it('accepts a shared video even when thumbnail is undefined', () => {
    const file = baseFile({
      is_owner: false,
      mime: 'video/mp4',
      size: 999_999,
      thumbnail: undefined,
      share_role: 'reader'
    })
    expect(isPreviewable(file)).toBe(true)
  })

  it('rejects an unknown mime type when no thumbnail is present', () => {
    const file = baseFile({
      is_owner: false,
      mime: 'application/octet-stream',
      size: 100,
      thumbnail: undefined,
      share_role: 'reader'
    })
    expect(isPreviewable(file)).toBe(false)
  })

  it('rejects a file whose upload never finished', () => {
    const file = baseFile({
      mime: 'image/png',
      size: 12_345,
      thumbnail: 'data:image/png;base64,XXX',
      finished_upload_at: undefined
    })
    expect(isPreviewable(file)).toBe(false)
  })
})

describe('TableFileRow: still-uploading row', () => {
  it('marks the row as uploading while the queue is working on it', () => {
    const file = baseFile({ finished_upload_at: undefined, chunks: 0 })
    uploadStore().running.push(file as UploadAppFile)

    const wrapper = mountRow(file)
    const progress = wrapper.find('.border-greeny-500')

    expect(wrapper.find('[data-testid="uploading-icon"]').exists()).toBe(true)
    expect(progress.attributes('style')).toContain('width: 0%')
  })

  it('marks an unfinished row with no live transfer as stalled, not uploading', () => {
    // After a refresh the in-memory queue is empty — the row must not sit
    // on a progress bar that will never move.
    const wrapper = mountRow(baseFile({ finished_upload_at: undefined, chunks: 0 }))

    expect(wrapper.find('[data-testid="uploading-icon"]').exists()).toBe(false)
    expect(wrapper.find('[data-testid="stalled-upload-icon"]').exists()).toBe(true)
    expect(wrapper.find('.border-greeny-500').exists()).toBe(false)
  })

  it('leaves a finished row without the uploading affordances', () => {
    const wrapper = mountRow(baseFile())

    expect(wrapper.find('[data-testid="uploading-icon"]').exists()).toBe(false)
    expect(wrapper.find('[data-testid="stalled-upload-icon"]').exists()).toBe(false)
    expect(wrapper.find('.border-greeny-500').exists()).toBe(false)
  })
})

describe('TableFileRow: double-click routing on shared previewable rows', () => {
  beforeEach(() => {
    routerPush.mockClear()
  })

  function doubleClickRow(wrapper: ReturnType<typeof mountRow>): Promise<void> {
    // The row listens for the browser's own dblclick rather than counting
    // clicks against a timer, so this drives the real event.
    return wrapper.find('button').trigger('dblclick') as Promise<void>
  }

  it('shared image with finished upload routes to file-preview (B3)', async () => {
    const wrapper = mountRow(
      baseFile({
        id: 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee',
        is_owner: false,
        mime: 'image/png',
        size: 12_345,
        finished_upload_at: 1_700_000_000,
        share_role: 'reader',
        thumbnail: undefined
      })
    )
    await doubleClickRow(wrapper)
    expect(routerPush).toHaveBeenCalledWith({
      name: 'file-preview',
      params: { id: 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee' }
    })
  })

  it('owned image still routes to file-preview', async () => {
    const wrapper = mountRow(
      baseFile({
        id: 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee',
        is_owner: true,
        mime: 'image/png',
        size: 12_345,
        finished_upload_at: 1_700_000_000,
        thumbnail: 'data:image/png;base64,XXX'
      })
    )
    await doubleClickRow(wrapper)
    expect(routerPush).toHaveBeenCalledWith({
      name: 'file-preview',
      params: { id: 'aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee' }
    })
  })
})

describe('TableFileRow: narrow screens', () => {
  const originalMatchMedia = window.matchMedia

  function setNarrow(narrow: boolean) {
    window.matchMedia = ((query: string) => ({
      matches: query === '(min-width: 640px)' ? !narrow : false,
      media: query,
      onchange: null,
      addListener: () => undefined,
      removeListener: () => undefined,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      dispatchEvent: () => false
    })) as unknown as typeof window.matchMedia
  }

  function touchDown(wrapper: ReturnType<typeof mountRow>, file: AppFile) {
    wrapper.get(`[data-testid="file-row-${file.name}"]`).element.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        cancelable: true,
        pointerType: 'touch',
        clientX: 2,
        clientY: 2
      })
    )
  }

  afterEach(() => {
    window.matchMedia = originalMatchMedia
    vi.useRealTimers()
    routerPush.mockClear()
  })

  it('opens a folder on a single tap instead of selecting it', async () => {
    setNarrow(true)
    const file = baseFile({ mime: 'dir', name: 'photos' })
    const wrapper = mountRow(file)
    await wrapper.find('button[data-row-nav]').trigger('click')
    expect(routerPush).toHaveBeenCalledWith({ name: 'files', params: { file_id: file.id } })
    expect(wrapper.emitted('select-one')).toBeFalsy()
    expect(wrapper.emitted('deselect-all')).toBeFalsy()
  })

  it('still selects a folder on click at sm and above', async () => {
    setNarrow(false)
    const file = baseFile({ mime: 'dir', name: 'photos' })
    const wrapper = mountRow(file)
    await wrapper.find('button[data-row-nav]').trigger('click')
    expect(routerPush).not.toHaveBeenCalled()
    expect(wrapper.emitted('select-one')).toEqual([[true, file]])
  })

  it('keeps shift-click and ctrl-click as selection below sm', async () => {
    setNarrow(true)
    const file = baseFile({ mime: 'dir', name: 'photos' })
    const shift = mountRow(file)
    await shift.find('button[data-row-nav]').trigger('click', { shiftKey: true })
    expect(shift.emitted('select-range')).toEqual([[file]])
    expect(routerPush).not.toHaveBeenCalled()

    routerPush.mockClear()
    const ctrl = mountRow(file)
    await ctrl.find('button[data-row-nav]').trigger('click', { ctrlKey: true })
    expect(ctrl.emitted('select-one')).toEqual([[true, file]])
    expect(routerPush).not.toHaveBeenCalled()
  })

  it('still selects a file, including a previewable one, on a single tap', async () => {
    setNarrow(true)
    const file = baseFile({
      mime: 'image/png',
      size: 12_345,
      thumbnail: 'data:image/png;base64,XXX'
    })
    const wrapper = mountRow(file)
    await wrapper.find('button[data-row-nav]').trigger('click')
    expect(routerPush).not.toHaveBeenCalled()
    expect(wrapper.emitted('select-one')).toEqual([[true, file]])
  })

  it('emits actions on a long press and suppresses the click that follows', async () => {
    setNarrow(true)
    vi.useFakeTimers()
    const file = baseFile()
    const wrapper = mountRow(file)
    touchDown(wrapper, file)
    await vi.advanceTimersByTimeAsync(499)
    expect(wrapper.emitted('actions')).toBeFalsy()
    await vi.advanceTimersByTimeAsync(1)
    expect(wrapper.emitted('actions')?.[0]?.[0]).toMatchObject({ id: file.id })

    const click = new MouseEvent('click', { bubbles: true, cancelable: true })
    wrapper.get('button[data-row-nav]').element.dispatchEvent(click)
    expect(click.defaultPrevented).toBe(true)
    expect(wrapper.emitted('select-one')).toBeFalsy()
  })

  it('does not open actions when the touch moves or the pointer is a mouse', async () => {
    setNarrow(true)
    vi.useFakeTimers()
    const file = baseFile()
    const wrapper = mountRow(file)
    touchDown(wrapper, file)
    window.dispatchEvent(
      new PointerEvent('pointermove', { pointerType: 'touch', clientX: 40, clientY: 2 })
    )
    await vi.advanceTimersByTimeAsync(500)
    expect(wrapper.emitted('actions')).toBeFalsy()

    wrapper.get(`[data-testid="file-row-${file.name}"]`).element.dispatchEvent(
      new PointerEvent('pointerdown', {
        bubbles: true,
        cancelable: true,
        pointerType: 'mouse',
        clientX: 2,
        clientY: 2
      })
    )
    await vi.advanceTimersByTimeAsync(500)
    expect(wrapper.emitted('actions')).toBeFalsy()
  })
})
