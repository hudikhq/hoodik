<script setup lang="ts">
import { RouterView, useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import DebugOverlay from '@/components/ui/DebugOverlay.vue'
import RouteLoadingBar from '@/components/ui/RouteLoadingBar.vue'

const { t } = useI18n()

function isStaleChunk(item: { data?: unknown }) {
  return Boolean(
    item.data &&
      typeof item.data === 'object' &&
      (item.data as { staleChunk?: boolean }).staleChunk
  )
}

function reloadPage() {
  window.location.reload()
}

// The boot splash in index.html sits outside #app, because mounting only
// means the shell arrived — the first view is a lazy chunk that may still
// be downloading. Router readiness is the moment something real renders.
useRouter()
  .isReady()
  .finally(() => document.getElementById('boot')?.remove())
</script>

<template>
  <notifications class="m-4 text-lg" :pause-on-hover="true">
    <template #body="props">
      <div
        class="vue-notification-template vue-notification"
        :class="props.item.type"
        @click="isStaleChunk(props.item) ? undefined : props.close()"
      >
        <div v-if="props.item.title" class="notification-title">{{ props.item.title }}</div>
        <div class="notification-content">{{ props.item.text }}</div>
        <button
          v-if="isStaleChunk(props.item)"
          type="button"
          class="mt-2 font-semibold underline"
          data-testid="stale-chunk-reload"
          @click.stop="reloadPage"
        >
          {{ t('errors.staleChunkReload') }}
        </button>
      </div>
    </template>
  </notifications>
  <RouteLoadingBar />
  <RouterView />
  <DebugOverlay />
</template>
