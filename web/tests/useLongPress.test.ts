import { afterEach, describe, expect, it, vi } from 'vitest'
import { mount, type VueWrapper } from '@vue/test-utils'
import { defineComponent, h } from 'vue'
import { isBelowSm, LONG_PRESS_MS, useLongPress } from '../src/composables/useLongPress'

let wrapper: VueWrapper | null = null

function mountPress(onLongPress: () => void) {
  let api: ReturnType<typeof useLongPress> | null = null
  wrapper = mount(
    defineComponent({
      setup() {
        api = useLongPress(onLongPress)
        return () => h('div')
      }
    })
  )
  if (!api) throw new Error('long press composable did not register')
  return api
}

function touchDown(x = 0, y = 0) {
  return new PointerEvent('pointerdown', {
    bubbles: true,
    cancelable: true,
    pointerType: 'touch',
    clientX: x,
    clientY: y
  })
}

describe('isBelowSm', () => {
  const original = window.matchMedia

  afterEach(() => {
    window.matchMedia = original
  })

  it('is false when matchMedia is missing', () => {
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: undefined
    })
    expect(isBelowSm()).toBe(false)
  })

  it('is false when matchMedia throws', () => {
    window.matchMedia = () => {
      throw new Error('no media')
    }
    expect(isBelowSm()).toBe(false)
  })

  it('follows the sm query', () => {
    window.matchMedia = ((query: string) => ({
      matches: query === '(min-width: 640px)',
      media: query
    })) as unknown as typeof window.matchMedia
    expect(isBelowSm()).toBe(false)

    window.matchMedia = (() => ({
      matches: false,
      media: '(min-width: 640px)'
    })) as unknown as typeof window.matchMedia
    expect(isBelowSm()).toBe(true)
  })
})

describe('useLongPress', () => {
  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
    vi.useRealTimers()
  })

  it('fires after the delay on a touch pointer', () => {
    vi.useFakeTimers()
    const onLongPress = vi.fn()
    const api = mountPress(onLongPress)

    api.onPointerDown(touchDown())
    vi.advanceTimersByTime(LONG_PRESS_MS - 1)
    expect(onLongPress).not.toHaveBeenCalled()
    vi.advanceTimersByTime(1)
    expect(onLongPress).toHaveBeenCalledTimes(1)
  })

  it('ignores mouse pointers', () => {
    vi.useFakeTimers()
    const onLongPress = vi.fn()
    const api = mountPress(onLongPress)

    api.onPointerDown(
      new PointerEvent('pointerdown', { pointerType: 'mouse', clientX: 0, clientY: 0 })
    )
    vi.advanceTimersByTime(LONG_PRESS_MS)
    expect(onLongPress).not.toHaveBeenCalled()
  })

  it('cancels when the touch is released early', () => {
    vi.useFakeTimers()
    const onLongPress = vi.fn()
    const api = mountPress(onLongPress)

    api.onPointerDown(touchDown())
    vi.advanceTimersByTime(LONG_PRESS_MS - 1)
    window.dispatchEvent(new PointerEvent('pointerup', { pointerType: 'touch' }))
    vi.advanceTimersByTime(LONG_PRESS_MS)
    expect(onLongPress).not.toHaveBeenCalled()
  })

  it('cancels when the touch moves, and still allows the click', () => {
    vi.useFakeTimers()
    const onLongPress = vi.fn()
    const api = mountPress(onLongPress)

    api.onPointerDown(touchDown(0, 0))
    window.dispatchEvent(
      new PointerEvent('pointermove', { pointerType: 'touch', clientX: 24, clientY: 0 })
    )
    vi.advanceTimersByTime(LONG_PRESS_MS)

    const click = new MouseEvent('click', { bubbles: true, cancelable: true })
    api.onClickCapture(click)
    expect(onLongPress).not.toHaveBeenCalled()
    expect(click.defaultPrevented).toBe(false)
  })

  it('cancels when the pointer is cancelled', () => {
    vi.useFakeTimers()
    const onLongPress = vi.fn()
    const api = mountPress(onLongPress)

    api.onPointerDown(touchDown())
    window.dispatchEvent(new PointerEvent('pointercancel', { pointerType: 'touch' }))
    vi.advanceTimersByTime(LONG_PRESS_MS)
    expect(onLongPress).not.toHaveBeenCalled()
  })

  it('swallows only the click that follows a completed long press', () => {
    vi.useFakeTimers()
    const onLongPress = vi.fn()
    const api = mountPress(onLongPress)

    api.onPointerDown(touchDown())
    vi.advanceTimersByTime(LONG_PRESS_MS)
    expect(onLongPress).toHaveBeenCalledTimes(1)

    const click = new MouseEvent('click', { bubbles: true, cancelable: true })
    api.onClickCapture(click)
    expect(click.defaultPrevented).toBe(true)
    expect(click.cancelBubble).toBe(true)

    const next = new MouseEvent('click', { bubbles: true, cancelable: true })
    api.onClickCapture(next)
    expect(next.defaultPrevented).toBe(false)
  })

  it('does not fire after unmount', () => {
    vi.useFakeTimers()
    const onLongPress = vi.fn()
    const api = mountPress(onLongPress)

    api.onPointerDown(touchDown())
    wrapper?.unmount()
    wrapper = null
    vi.advanceTimersByTime(LONG_PRESS_MS)
    expect(onLongPress).not.toHaveBeenCalled()
  })
})
