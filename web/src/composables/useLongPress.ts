import { onUnmounted } from 'vue'

/** Tailwind's `sm` screen starts at 640px. */
export const SM_MIN_WIDTH_QUERY = '(min-width: 640px)'

export const LONG_PRESS_MS = 500

const MOVE_CANCEL_PX = 10

/**
 * True when the viewport is below Tailwind's `sm` breakpoint.
 * A missing or broken `matchMedia` (some test environments) counts as
 * not narrow, so click behaviour stays the desktop default.
 */
export function isBelowSm(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false
  }

  try {
    const query = window.matchMedia(SM_MIN_WIDTH_QUERY)
    return query?.matches === false
  } catch {
    return false
  }
}

/**
 * Arms a timer on a touch pointer and calls `onLongPress` after
 * `duration` ms. Movement past a few pixels, or release, cancels it.
 * The click the browser fires after a completed long press is swallowed
 * once, so a tap handler on the same row does not also run.
 */
export function useLongPress(onLongPress: () => void, duration = LONG_PRESS_MS) {
  // DOM `setTimeout` returns a number. Node's `ReturnType<typeof setTimeout>`
  // is a Timeout object, and this project typechecks with both libs loaded.
  let timer: number | null = null
  let startX = 0
  let startY = 0
  let tracking = false
  let suppressClick = false

  function clearTimer() {
    if (timer !== null) {
      window.clearTimeout(timer)
      timer = null
    }
  }

  function stopTracking() {
    tracking = false
    clearTimer()
    window.removeEventListener('pointermove', onPointerMove)
    window.removeEventListener('pointerup', onPointerUp)
    window.removeEventListener('pointercancel', onPointerUp)
  }

  function onPointerMove(event: PointerEvent) {
    if (!tracking || timer === null) return
    const dx = event.clientX - startX
    const dy = event.clientY - startY
    if (dx * dx + dy * dy > MOVE_CANCEL_PX * MOVE_CANCEL_PX) {
      clearTimer()
    }
  }

  function onPointerUp() {
    stopTracking()
  }

  function onPointerDown(event: PointerEvent) {
    if (event.pointerType !== 'touch') return
    stopTracking()
    tracking = true
    startX = event.clientX
    startY = event.clientY
    window.addEventListener('pointermove', onPointerMove)
    window.addEventListener('pointerup', onPointerUp)
    window.addEventListener('pointercancel', onPointerUp)
    timer = window.setTimeout(() => {
      timer = null
      suppressClick = true
      onLongPress()
    }, duration)
  }

  function onClickCapture(event: MouseEvent) {
    if (!suppressClick) return
    suppressClick = false
    event.preventDefault()
    event.stopPropagation()
  }

  onUnmounted(stopTracking)

  return { onPointerDown, onPointerMove, onPointerUp, onClickCapture }
}
