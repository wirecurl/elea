import { act, createEvent, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'

import type { Mask } from '@/lib/api/schema.gen'
import { UNEDITED } from '@/lib/photo-edit'
import { m } from '@/paraglide/messages'
import { renderApp } from '@/test/app'
import { api, edited, editorEnvironment, openEditor, photo, pressed, type User } from '@/test/photo-editor'
import { detail } from '@/test/timeline'

editorEnvironment()
// Nothing glides, so each change is there at once.
beforeEach(() => {
  vi.stubGlobal('matchMedia', (query: string) => ({
    matches: query.includes('reduced-motion'),
    addEventListener: () => {},
    removeEventListener: () => {},
  }))
})

const round: Mask = { circle: { centre: [0.5, 0.3], radii: [0.2, 0.1], feather: 50 } }

const photoOf = (editor: HTMLElement) => {
  const image = editor.querySelector('img')
  if (!image) throw new Error('no photo')
  return image
}
const stageOf = (editor: HTMLElement) => {
  const stage = photoOf(editor).closest('.bg-viewer')
  if (!stage) throw new Error('no stage')
  return stage
}
/** How wide the photo of 3000 pixels is, and where its left edge is. */
const widthOf = (editor: HTMLElement) => Math.round(Number.parseFloat(photoOf(editor).style.width))
const leftOf = (editor: HTMLElement) =>
  Math.round(Number.parseFloat(photoOf(editor).parentElement?.parentElement?.style.left ?? ''))
const pointer = (pointerId: number, x: number, y = 400, pointerType = 'mouse') => ({
  pointerId,
  pointerType,
  button: 0,
  clientX: x,
  clientY: y,
})
/** Turns the wheel over the photo, whose events have no keys and no place in happy-dom. */
function wheel(editor: HTMLElement, turn: { deltaX?: number; deltaY?: number; ctrlKey?: boolean }) {
  const { ctrlKey = false, ...way } = turn
  const event = createEvent.wheel(stageOf(editor), way)
  Object.assign(event, { ctrlKey, metaKey: false, clientX: 500, clientY: 400 })
  fireEvent(stageOf(editor), event)
}
/** In 1000 pixels less the margins. */
const FITS = 976

async function openAt(user: User, part = m.edit_light()) {
  const editor = await openEditor(user)
  await user.click(within(editor).getByRole('tab', { name: part }))
  await waitFor(() => expect(widthOf(editor)).toBe(FITS))
  return editor
}

describe('zoom in the editor', () => {
  it('goes to actual pixels at a double click, with what is there staying there, and back', async () => {
    api()
    const { user } = renderApp('/photos/a')
    const editor = await openAt(user)
    fireEvent.doubleClick(stageOf(editor), { clientX: 12 + FITS / 4, clientY: 400 })
    expect(widthOf(editor)).toBe(3000)
    expect(leftOf(editor)).toBe(Math.round(12 + FITS / 4 - 750))
    expect(within(editor).getByRole('button', { name: m.zoom_reset() }).textContent).toBe('100 %')
    fireEvent.doubleClick(stageOf(editor), { clientX: 700, clientY: 400 })
    expect(widthOf(editor)).toBe(FITS)
  })

  it('works by key and button, but not while the photo is cropped', async () => {
    api()
    const { user } = renderApp('/photos/a')
    const editor = await openAt(user)
    await user.keyboard('+')
    expect(widthOf(editor)).toBe(2 * FITS)
    await user.click(within(editor).getByRole('button', { name: m.zoom_in() }))
    expect(widthOf(editor)).toBe(4 * FITS)
    await user.click(within(editor).getByRole('tab', { name: m.edit_crop() }))
    const whole = widthOf(editor)
    expect(whole).toBeLessThan(FITS)
    expect(within(editor).queryByRole('button', { name: m.zoom_in() })).toBeNull()
    await user.keyboard('+')
    fireEvent.doubleClick(stageOf(editor), { clientX: 300, clientY: 400 })
    wheel(editor, { deltaY: -100, ctrlKey: true })
    expect(widthOf(editor)).toBe(whole)
    await user.click(within(editor).getByRole('tab', { name: m.edit_light() }))
    expect(widthOf(editor)).toBe(4 * FITS)
    await user.keyboard('0')
    expect(widthOf(editor)).toBe(FITS)
  })

  it('follows the wheel with Ctrl, and without it the photo moves', async () => {
    api()
    const { user } = renderApp('/photos/a')
    const editor = await openAt(user)
    wheel(editor, { deltaY: 300 })
    expect(widthOf(editor)).toBe(FITS)
    // One notch of a mouse is no more than a short pinch.
    for (let notch = 0; notch < 4; notch += 1) wheel(editor, { deltaY: -120, ctrlKey: true })
    expect(widthOf(editor)).toBe(Math.round(FITS * Math.E))
    const left = leftOf(editor)
    wheel(editor, { deltaX: 50 })
    expect(leftOf(editor)).toBe(left - 50)
  })

  it('follows a drag beside the tools, and with the space bar one on them', async () => {
    api(edited({ settings: { ...UNEDITED, masks: [round] } }))
    const { user } = renderApp('/photos/a')
    const editor = await openAt(user, m.edit_masks())
    const stage = stageOf(editor)
    fireEvent.doubleClick(stage, { clientX: 500, clientY: 400 })
    const left = leftOf(editor)
    const drag = (target: Element, pointerId: number) => {
      fireEvent.pointerDown(target, pointer(pointerId, 500))
      fireEvent.pointerMove(target, pointer(pointerId, 530))
      fireEvent.pointerUp(target, pointer(pointerId, 530))
    }
    drag(stage, 1)
    expect(leftOf(editor)).toBe(left + 30)
    const undo = within(editor).getByRole('button', { name: m.edit_undo() })
    const isUnchanged = () => undo.getAttribute('aria-disabled') === 'true' || undo.hasAttribute('disabled')
    expect(isUnchanged()).toBe(true)

    // The button that was clicked last keeps the focus, but the pointer is over the photo.
    const area = within(editor).getByRole('button', { name: m.edit_mask_area() })
    await user.click(area)
    expect(pressed(editor, m.edit_mask_area())).toBe('true')
    fireEvent.pointerMove(stage, pointer(1, 500))
    await user.keyboard('{ >}')
    const over = stage.querySelector('.cursor-grab')
    if (!over) throw new Error('the photo is not held')
    drag(over, 2)
    expect(leftOf(editor)).toBe(left + 60)
    await user.keyboard('{/ }')
    expect(stage.querySelector('.cursor-grab')).toBeNull()
    expect(pressed(editor, m.edit_mask_area())).toBe('true')
    expect(isUnchanged()).toBe(true)

    drag(within(editor).getByRole('slider', { name: m.edit_mask_move() }), 3)
    expect(leftOf(editor)).toBe(left + 60)
    expect(isUnchanged()).toBe(false)
  })

  it('leaves the space bar to a button that was reached by key', async () => {
    api(edited({ settings: { ...UNEDITED, masks: [round] } }))
    const { user } = renderApp('/photos/a')
    const editor = await openAt(user, m.edit_masks())
    fireEvent.pointerMove(stageOf(editor), pointer(1, 500))
    act(() => within(editor).getByRole('button', { name: m.edit_mask_area() }).focus())
    await user.keyboard(' ')
    expect(pressed(editor, m.edit_mask_area())).toBe('true')
  })

  it('takes two fingers from a tool, which leaves everything as it was', async () => {
    api(edited({ settings: { ...UNEDITED, masks: [round] } }))
    const { user } = renderApp('/photos/a')
    const editor = await openAt(user, m.edit_masks())
    const stage = stageOf(editor)
    const move = within(editor).getByRole('slider', { name: m.edit_mask_move() })
    const place = () => [move.style.left, move.style.top].map((side) => Number.parseFloat(side) / widthOf(editor))
    const before = place()
    // Later than 300 ms the second finger takes nothing back, and a busy machine may take that long.
    const clock = vi.spyOn(performance, 'now').mockReturnValue(performance.now())
    fireEvent.pointerDown(move, pointer(1, 400, 400, 'touch'))
    // A finger that only trembles moves nothing yet.
    fireEvent.pointerMove(move, pointer(1, 403, 400, 'touch'))
    expect(place()).toEqual(before)
    fireEvent.pointerMove(move, pointer(1, 420, 400, 'touch'))
    expect(place()).not.toEqual(before)
    fireEvent.pointerDown(stage, pointer(2, 520, 400, 'touch'))
    fireEvent.lostPointerCapture(move, pointer(1, 420, 400, 'touch'))
    fireEvent.pointerMove(stage, pointer(2, 620, 400, 'touch'))
    expect(widthOf(editor)).toBe(2 * FITS)
    expect(place().map((part) => part.toFixed(6))).toEqual(before.map((part) => part.toFixed(6)))
    clock.mockRestore()
    fireEvent.pointerUp(stage, pointer(1, 420, 400, 'touch'))
    fireEvent.pointerUp(stage, pointer(2, 620, 400, 'touch'))
    fireEvent.pointerDown(stage, pointer(3, 300, 400, 'touch'))
    const left = leftOf(editor)
    fireEvent.pointerMove(stage, pointer(3, 290, 400, 'touch'))
    expect(leftOf(editor)).toBe(left - 10)
  })
})

describe('an enlarged photo in the editor', () => {
  /** Settles how the file of the photo loads. */
  function loading() {
    const decoded = { url: '', done: () => {}, fail: () => {} }
    vi.spyOn(HTMLImageElement.prototype, 'decode').mockImplementation(function (this: HTMLImageElement) {
      if (!this.src.includes('original')) return Promise.reject(new Error('not decoded'))
      decoded.url = this.src
      return new Promise((resolve, reject) => Object.assign(decoded, { done: resolve, fail: reject }))
    })
    return decoded
  }
  const zoomIn = (editor: HTMLElement) => fireEvent.doubleClick(stageOf(editor), { clientX: 500, clientY: 400 })
  const states = () => screen.getAllByRole('status').map(({ textContent }) => textContent)

  it('reads the file, and says when that fails', async () => {
    const decoded = loading()
    api()
    const { user } = renderApp('/photos/a')
    const editor = await openAt(user)
    expect(decoded.url).toBe('')
    zoomIn(editor)
    await waitFor(() => expect(states()).toContain(m.zoom_full_loading()))
    // Asked for in an effect, a moment after the page says so.
    await waitFor(() => expect(decoded.url).toContain('/api/assets/a/resources/a-r/original'))
    vi.spyOn(HTMLImageElement.prototype, 'naturalWidth', 'get').mockReturnValue(0)
    act(() => decoded.fail())
    await waitFor(() => expect(states()).toContain(m.zoom_full_failed()))
  })

  it('says so when the browser does not decode the file', async () => {
    const decoded = loading()
    api(null, {}, { resources: detail(photo).resources.map((file) => ({ ...file, mimeType: 'image/heic' })) })
    const { user } = renderApp('/photos/a')
    const editor = await openAt(user)
    zoomIn(editor)
    await waitFor(() => expect(states()).toContain(m.zoom_full_unsupported()))
    expect(decoded.url).toBe('')
  })
})
