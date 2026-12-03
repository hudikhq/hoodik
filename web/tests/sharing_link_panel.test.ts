import { beforeEach, describe, expect, it, vi } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createRouter, createMemoryHistory } from 'vue-router'

import SharingLinkPanel from '../src/components/links/SharingLinkPanel.vue'
import type { AppLink, FilesStore, KeyPair, LinksStore } from '../types'

const clipboard = vi.hoisted(() => ({
  toClipboard: vi.fn(async () => undefined)
}))

vi.mock('vue-clipboard3', () => ({
  default: () => clipboard
}))

const LINK_ID = 'cccccccc-cccc-cccc-cccc-cccccccccccc'
const LINK_KEY = 'ab12cd34'

const router = createRouter({
  history: createMemoryHistory(),
  routes: [{ path: '/l/:link_id', name: 'links-view', component: { template: '<div />' } }]
})

function sampleLink(): AppLink {
  return {
    id: LINK_ID,
    file_id: '11111111-1111-1111-1111-111111111111',
    owner_id: 'aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa',
    owner_email: 'alice@example.com',
    owner_pubkey: 'pub',
    file_size: 1024,
    file_mime: 'application/pdf',
    signature: 'sig',
    downloads: 0,
    encrypted_name: '',
    encrypted_link_key: '',
    created_at: 1_700_003_000,
    file_modified_at: 1_700_003_000,
    name: 'doc.pdf',
    link_key: new Uint8Array([1, 2, 3]),
    link_key_hex: LINK_KEY
  } as AppLink
}

function mountPanel() {
  const links = {
    get: vi.fn(),
    create: vi.fn(),
    remove: vi.fn(),
    expire: vi.fn(),
    upsertItem: vi.fn(),
    removeItem: vi.fn()
  }
  const storage = { find: vi.fn() }
  const wrapper = mount(SharingLinkPanel, {
    props: {
      source: sampleLink(),
      storage: storage as unknown as FilesStore,
      links: links as unknown as LinksStore,
      kp: { input: 'priv', publicKey: 'pub' } as unknown as KeyPair
    },
    global: { plugins: [router] }
  })
  return { wrapper, links, storage }
}

describe('SharingLinkPanel public URL', () => {
  beforeEach(() => {
    clipboard.toClipboard.mockClear()
  })

  it('copies the full URL and, separately, the URL without the key', async () => {
    const { wrapper, links, storage } = mountPanel()
    await flushPromises()

    const full = (wrapper.get('input[name="link"]').element as HTMLInputElement).value
    expect(full.endsWith(`#${LINK_KEY}`)).toBe(true)
    expect(wrapper.find('[data-testid="sharing-link-url"]').exists()).toBe(true)
    expect(wrapper.find('[data-testid="sharing-link-key"]').exists()).toBe(false)
    expect(wrapper.find('[name="links-view"]').exists()).toBe(true)

    await wrapper.get('[data-testid="sharing-link-copy-with-key"]').trigger('click')
    expect(clipboard.toClipboard).toHaveBeenCalledWith(full)

    await wrapper.get('[data-testid="sharing-link-copy-without-key"]').trigger('click')
    const without = clipboard.toClipboard.mock.calls.at(-1)?.[0]
    expect(without).toBe(full.slice(0, full.indexOf('#')))
    expect(without).not.toContain('#')
    expect(without).not.toContain(LINK_KEY)

    const keyField = wrapper.get('[data-testid="sharing-link-key"]')
    const keyInput = keyField.get('input').element as HTMLInputElement
    expect(keyInput.value).toBe(LINK_KEY)
    expect(keyInput.readOnly).toBe(true)
    expect(keyField.text()).toContain('The recipient needs this key to open the file.')

    // Revealing the key is local. The panel must not post it anywhere.
    expect(links.get).not.toHaveBeenCalled()
    expect(links.create).not.toHaveBeenCalled()
    expect(links.expire).not.toHaveBeenCalled()
    expect(links.remove).not.toHaveBeenCalled()
    expect(storage.find).not.toHaveBeenCalled()
  })
})
