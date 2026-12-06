<script setup lang="ts">
import { stats } from '!/admin/files'
import { totalFilesOf, totalSizeOf } from '!/usage-totals'
import { computed, onMounted, ref } from 'vue'
import CardBox from '@/components/ui/CardBox.vue'
import CardBoxComponentHeader from '@/components/ui/CardBoxComponentHeader.vue'
import { formatSize } from '!/index'
import type { Response } from 'types/admin/files'
import { mdiRefresh } from '@mdi/js'

const props = defineProps<{
  class?: string
}>()

const data = ref<Response>()

const usedBytes = computed(() => totalSizeOf(data.value))
const totalFiles = computed(() => totalFilesOf(data.value))
const totalBytes = computed(() => data.value?.available_space ?? 0)

const usedSpace = computed(() => formatSize(usedBytes.value))
const availableSpace = computed(() => totalBytes.value ? formatSize(totalBytes.value) : '—')

const usagePercent = computed(() => {
  if (!totalBytes.value) return 0
  return Math.min(100, Math.round((usedBytes.value / totalBytes.value) * 100))
})

const usageColor = computed(() => {
  if (usagePercent.value >= 90) return 'bg-redish-500'
  if (usagePercent.value >= 70) return 'bg-orangy-400'
  return 'bg-greeny-500'
})

const refresh = async () => {
  data.value = await stats()
}

onMounted(refresh)
</script>
<template>
  <div :class="props.class">
    <CardBox class="flex w-full">
      <CardBoxComponentHeader :title="$t('admin.stats.storageOverview')" :button-icon="mdiRefresh" @button-click="refresh" />

      <div class="-mx-4 -mb-4">
        <!-- Usage bar -->
        <div class="px-4 py-3 border-b border-paper-200 dark:border-brownish-700/50">
          <div class="flex justify-between items-baseline mb-1.5">
            <span class="text-sm font-medium">{{ $t('admin.stats.used', { size: usedSpace }) }}</span>
            <span class="text-xs text-brownish-400 dark:text-brownish-50">{{ $t('admin.stats.ofTotal', { size: availableSpace }) }}</span>
          </div>
          <div class="h-2 bg-paper-100 dark:bg-brownish-700 rounded-full overflow-hidden">
            <div
              :class="usageColor"
              class="h-2 rounded-full transition-[width] duration-700"
              :style="{ width: usagePercent + '%' }"
            />
          </div>
          <p class="text-xs text-brownish-400 dark:text-brownish-50 mt-1.5">{{ $t('admin.stats.capacityUsed', { percent: usagePercent }) }}</p>
        </div>

        <div v-if="data" class="px-4 py-3 flex items-center justify-between">
          <span class="text-xs text-brownish-400 dark:text-brownish-50">{{ $t('files.stats.totalFiles') }}</span>
          <span class="text-sm font-medium" data-testid="admin-total-files">{{ totalFiles }}</span>
        </div>
      </div>
    </CardBox>
  </div>
</template>
