<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import useClipboard from 'vue-clipboard3'
import {
  mdiTrashCan,
  mdiOpenInNew,
  mdiDelete,
  mdiCheck,
  mdiPencil,
  mdiClose
} from '@mdi/js'

import BaseButton from '@/components/ui/BaseButton.vue'
import BaseButtonConfirm from '@/components/ui/BaseButtonConfirm.vue'
import PuppyLoader from '@/components/ui/PuppyLoader.vue'
import { AppField, AppDateTime } from '@/components/form'

import { formatPrettyDate, formatSize, localDateFromUtcString } from '!/index'
import { prettyMime } from '@/utils/mime'
import * as logger from '!/logger'
import { unwrapOwnLinkKey } from '!/links/crypto'
import { useRouter } from 'vue-router'

import type {
  AppFile,
  AppLink,
  FilesStore,
  KeyPair,
  LinksStore
} from 'types'

const router = useRouter()
const { toClipboard } = useClipboard()

const props = defineProps<{
  /**
   * Source the panel reads from. Either a file (no link yet — create CTA),
   * or an existing AppLink (manage view), or undefined (empty placeholder
   * for an unloaded file).
   */
  source: AppFile | AppLink | undefined
  storage: FilesStore
  links: LinksStore
  kp: KeyPair
  /** When true, the panel renders the existing link / create CTA but
   *  every action is disabled with no inline explanation — the parent
   *  surface owns the rationale copy. */
  readOnly?: boolean
}>()

const emit = defineEmits<{
  (e: 'created', link: AppLink): void
  (e: 'removed', linkId: string): void
}>()

const loading = ref(false)
const loadingExpire = ref(false)
const loadedLink = ref<AppLink | undefined>()
const editExpire = ref(false)
const expiresAt = ref<Date | undefined>()
const showSeparateKey = ref(false)

const file = computed((): AppFile | undefined => {
  if (props.source && (props.source as AppFile)?.mime) {
    return props.source as AppFile
  }
  return undefined
})

const link = computed((): AppLink | undefined => {
  if (loadedLink.value) return loadedLink.value
  if (props.source && (props.source as AppLink)?.file_mime) {
    return props.source as AppLink
  }
  return undefined
})

const size = computed(() => (link.value ? formatSize(link.value.file_size) : '-'))
const created = computed(() =>
  link.value?.created_at ? formatPrettyDate(link.value.created_at) : ''
)
const downloads = computed(() => link.value?.downloads ?? 0)
const fileModifiedAt = computed(() =>
  link.value?.file_modified_at ? formatPrettyDate(link.value.file_modified_at) : ''
)
const linkExpiresAt = computed(() =>
  link.value?.expires_at ? formatPrettyDate(link.value.expires_at) : null
)
const isExpired = computed(() => {
  const now = new Date().valueOf() / 1000
  return link.value?.expires_at != null && link.value.expires_at < now
})

const linkKeyHex = computed(() => link.value?.link_key_hex || '')

const linkUrl = computed(() => {
  if (!link.value || !linkKeyHex.value) return null
  // Defensive against test mounts without a router plugin — the
  // production app always mounts under one, but vitest harnesses
  // sometimes don't and `useRouter()` returns undefined there.
  if (!router) return null
  const route = router.resolve({
    name: 'links-view',
    params: { link_id: link.value.id },
    hash: `#${linkKeyHex.value}`
  })
  return new URL(route.href, window.location.origin).href
})

/** Same public URL with the fragment removed. The fragment is the file key. */
const linkUrlWithoutKey = computed(() => {
  if (!linkUrl.value) return null
  const hashAt = linkUrl.value.indexOf('#')
  return hashAt === -1 ? linkUrl.value : linkUrl.value.slice(0, hashAt)
})

const copyWithKey = () => {
  if (!linkUrl.value) return
  void toClipboard(linkUrl.value)
}

/**
 * Copies the URL without the fragment and reveals the key in this panel.
 * The key stays in the browser: nothing here sends it to the server.
 * The recipient page asks for it when the fragment is missing.
 */
const copyWithoutKey = () => {
  if (!linkUrlWithoutKey.value) return
  showSeparateKey.value = true
  void toClipboard(linkUrlWithoutKey.value)
}

/**
 * On the load, try to get the link
 */
const getIfExists = async () => {
  if (!file.value) return
  if (link.value) return

  logger.debug('Getting link if it exists for file', file.value)
  loading.value = true
  try {
    if (file.value.link) {
      const key = await unwrapOwnLinkKey(file.value.link.encrypted_link_key, props.kp)
      loadedLink.value = await props.links.get(file.value.link.id, key)
    }
  } finally {
    loading.value = false
  }
}

const create = async () => {
  if (!file.value || link.value || props.readOnly) return
  loading.value = true
  try {
    const fresh = await props.links.create(file.value, props.kp)
    // `links.create` returns the decrypted link but doesn't fan out into
    // the Pinia store — surfaces that read from `Links.items` (the
    // grants store, the public-links view) stay stale until we upsert
    // here.
    props.links.upsertItem(fresh)
    loadedLink.value = fresh
    emit('created', fresh)
    // The row's link badge refreshes behind the reveal — the copyable URL
    // is what the user is waiting for, not a directory re-list.
    void props.storage.find(props.kp, file.value.file_id ?? undefined, false)
  } finally {
    loading.value = false
  }
}

const remove = async () => {
  if (!link.value || props.readOnly) return
  loading.value = true
  try {
    const removedId = link.value.id
    await props.links.remove(removedId)
    props.links.removeItem(removedId)
    loadedLink.value = undefined
    emit('removed', removedId)
  } finally {
    loading.value = false
  }
}

const updateExpiry = async (value: Date | undefined) => {
  if (!link.value || props.readOnly) return
  loadingExpire.value = true
  try {
    loadedLink.value = await props.links.expire(link.value.id, value)
    expiresAt.value = value
    editExpire.value = false
  } finally {
    loadingExpire.value = false
  }
}

watch(() => props.source, () => { void getIfExists() }, { immediate: true })

watch(
  () => link.value,
  (v) => {
    if (!v) return
    expiresAt.value = v.expires_at ? localDateFromUtcString(v.expires_at) : undefined
  }
)

watch(
  () => link.value?.id,
  () => {
    showSeparateKey.value = false
  }
)
</script>

<template>
  <div v-if="!loading">
    <div v-if="link" class="space-y-3">
      <div
        v-if="isExpired"
        class="px-3 py-2 rounded-lg bg-redish-100 dark:bg-redish-900/40 text-redish-700 dark:text-redish-100 text-sm"
      >
        {{ $t('links.panel.expiredNotice') }}
      </div>

      <div v-if="linkUrl" class="space-y-1.5" data-testid="sharing-link-url">
        <AppField
          name="link"
          :label="$t('links.panel.publicUrl')"
          v-model="linkUrl"
          :allow-copy="true"
        />
        <div class="flex flex-wrap items-center gap-2">
          <BaseButton
            :label="$t('links.panel.copyWithKey')"
            color="dark"
            small
            data-testid="sharing-link-copy-with-key"
            @click.prevent="copyWithKey"
          />
          <BaseButton
            :label="$t('links.panel.copyWithoutKey')"
            color="dark"
            small
            data-testid="sharing-link-copy-without-key"
            @click.prevent="copyWithoutKey"
          />
        </div>
        <AppField
          v-if="showSeparateKey"
          name="link-key"
          :label="$t('links.panel.linkKey')"
          :model-value="linkKeyHex"
          :allow-copy="true"
          :help="$t('links.panel.linkKeyHelp')"
          readonly
          data-testid="sharing-link-key"
        />
        <div class="flex flex-wrap items-center gap-2">
          <BaseButton
            :title="$t('links.panel.openNewTab')"
            :label="$t('common.open')"
            :icon="mdiOpenInNew"
            color="dark"
            small
            :to="{ name: 'links-view', params: { link_id: link.id }, hash: `#${link.link_key_hex}` }"
            target="_blank"
            name="links-view"
          />
          <BaseButtonConfirm
            :title="$t('links.panel.deleteLinkTitle')"
            :label="$t('links.panel.deleteLink')"
            :confirm-label="$t('common.confirm')"
            :cancel-label="$t('common.cancel')"
            :icon="mdiTrashCan"
            color="danger"
            small
            :disabled="readOnly"
            data-testid="sharing-link-remove"
            @confirm="remove"
          />
        </div>
      </div>

      <dl
        class="grid grid-cols-1 sm:grid-cols-2 gap-x-4 gap-y-2 px-3 py-3 rounded-lg bg-paper-50 dark:bg-brownish-900/60 border border-paper-300 dark:border-brownish-700 text-sm"
      >
        <div class="flex justify-between sm:flex-col gap-1">
          <dt class="text-xs font-medium text-brownish-300 dark:text-brownish-50">{{ $t('common.name') }}</dt>
          <dd class="truncate text-right sm:text-left" :title="link.name">{{ link.name }}</dd>
        </div>
        <div class="flex justify-between sm:flex-col gap-1">
          <dt class="text-xs font-medium text-brownish-300 dark:text-brownish-50">{{ $t('common.type') }}</dt>
          <dd class="truncate text-right sm:text-left" :title="link.file_mime">
            {{ prettyMime(link.file_mime) }}
          </dd>
        </div>
        <div class="flex justify-between sm:flex-col gap-1">
          <dt class="text-xs font-medium text-brownish-300 dark:text-brownish-50">{{ $t('common.size') }}</dt>
          <dd class="text-right sm:text-left">{{ size }}</dd>
        </div>
        <div class="flex justify-between sm:flex-col gap-1">
          <dt class="text-xs font-medium text-brownish-300 dark:text-brownish-50">{{ $t('links.panel.downloads') }}</dt>
          <dd class="text-right sm:text-left">{{ downloads }}</dd>
        </div>
        <div class="flex justify-between sm:flex-col gap-1">
          <dt class="text-xs font-medium text-brownish-300 dark:text-brownish-50">{{ $t('links.panel.fileCreated') }}</dt>
          <dd class="text-right sm:text-left">{{ fileModifiedAt }}</dd>
        </div>
        <div class="flex justify-between sm:flex-col gap-1">
          <dt class="text-xs font-medium text-brownish-300 dark:text-brownish-50">{{ $t('links.panel.linkCreated') }}</dt>
          <dd class="text-right sm:text-left">{{ created }}</dd>
        </div>
      </dl>

      <div
        class="flex items-center justify-between gap-2 px-3 py-3 rounded-lg bg-paper-50 dark:bg-brownish-900/60 border border-paper-300 dark:border-brownish-700"
        v-if="!editExpire"
      >
        <div class="min-w-0">
          <div class="text-xs font-medium text-brownish-300 dark:text-brownish-50">{{ $t('links.expires') }}</div>
          <div class="text-sm truncate">{{ linkExpiresAt || $t('links.panel.noExpiry') }}</div>
        </div>
        <div class="flex gap-1.5 shrink-0">
          <BaseButton
            :title="$t('links.panel.removeExpiry')"
            :icon="mdiDelete"
            color="dark"
            small
            rounded-full
            :disabled="!expiresAt || loadingExpire || readOnly"
            @click.prevent="updateExpiry(undefined)"
          />
          <BaseButton
            :title="$t('links.panel.editExpiry')"
            :icon="mdiPencil"
            color="dark"
            small
            rounded-full
            :disabled="loadingExpire || readOnly"
            @click.prevent="editExpire = true"
          />
        </div>
      </div>
      <div
        v-else
        class="flex flex-col sm:flex-row sm:items-end gap-2 px-3 py-3 rounded-lg bg-paper-50 dark:bg-brownish-900/60 border border-paper-300 dark:border-brownish-700"
      >
        <div class="flex-1 min-w-0">
          <AppDateTime
            v-model="expiresAt"
            name="expires-at"
            :disabled="loadingExpire || readOnly"
            :min="new Date()"
          />
        </div>
        <div class="flex justify-end gap-1.5">
          <BaseButton
            :title="$t('links.panel.saveChanges')"
            :icon="mdiCheck"
            color="dark"
            small
            rounded-full
            :disabled="!expiresAt || loadingExpire || readOnly"
            @click.prevent="updateExpiry(expiresAt)"
          />
          <BaseButton
            :title="$t('links.panel.removeExpiry')"
            :icon="mdiDelete"
            color="dark"
            small
            rounded-full
            :disabled="!expiresAt || loadingExpire || readOnly"
            @click.prevent="updateExpiry(undefined)"
          />
          <BaseButton
            :title="$t('links.panel.cancelEditing')"
            :icon="mdiClose"
            color="dark"
            small
            rounded-full
            :disabled="loadingExpire"
            @click.prevent="editExpire = false"
          />
        </div>
      </div>
    </div>
    <div v-else class="space-y-4 px-3 py-4 rounded-lg bg-paper-50 dark:bg-brownish-900/60 border border-paper-300 dark:border-brownish-700">
      <p class="text-sm text-brownish-700 dark:text-brownish-50">
        {{ $t('links.panel.noLinkYet') }}
      </p>
      <BaseButton
        :title="$t('links.panel.createLink')"
        :label="$t('links.panel.createLink')"
        color="info"
        small
        data-testid="sharing-link-create"
        :disabled="readOnly"
        @click.prevent="create"
      />
    </div>
  </div>
  <PuppyLoader v-else />
</template>
