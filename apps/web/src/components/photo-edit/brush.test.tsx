import { fireEvent, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'

import type { Mask } from '@/lib/api/schema.gen'
import { MAX_STROKES } from '@/lib/masks'
import { UNEDITED } from '@/lib/photo-edit'
import { m } from '@/paraglide/messages'
import { renderApp } from '@/test/app'
import { addMask, current, named, names, openMasks, saved, settingsFor } from '@/test/editor-masks'
import { api, edited, editorEnvironment, pressed } from '@/test/photo-editor'

editorEnvironment()

const line: Mask = { gradient: { from: [0.5, 0.1], to: [0.5, 0.4] } }
const dab = { radius: 0.05, softness: 50, points: [[0.5, 0.3]] }
const withMasks = (...masks: Mask[]) => edited({ settings: { ...UNEDITED, masks } })

const BRUSH = m.edit_mask_brush()
/** The photo is 976 pixels wide in a stage of 1000 × 800. */
const WIDE = 976
const at = (x: number, y: number) => ({ clientX: 12 + x * WIDE, clientY: 400 + (y - 1 / 3) * WIDE })
/** The radius of a brush of the size it has at first. */
const RADIUS = 20 / WIDE

const layerOf = (editor: HTMLElement) => editor.querySelector('.cursor-none')
function paper(editor: HTMLElement) {
  const layer = layerOf(editor)
  if (!layer) throw new Error('nothing to paint on')
  return layer
}
const finger = (pointerId: number, [x, y]: number[]) => ({ pointerId, pointerType: 'touch', button: 0, ...at(x, y) })
function paint(editor: HTMLElement, ...[first, ...rest]: number[][]) {
  const layer = paper(editor)
  fireEvent.pointerDown(layer, finger(1, first))
  for (const place of rest) fireEvent.pointerMove(layer, finger(1, place))
  fireEvent.pointerUp(layer, finger(1, rest.at(-1) ?? first))
  fireEvent.lostPointerCapture(layer, finger(1, rest.at(-1) ?? first))
}
const brushOf = (editor: HTMLElement) => within(editor).queryByRole('group', { name: m.edit_brush() })
const amount = (editor: HTMLElement, name: string) => within(editor).getAllByRole<HTMLInputElement>('slider', { name })

describe('a brush in the editor', () => {
  it('begins a mask with its first stroke, and paints on in it', async () => {
    const calls = api()
    const { user } = renderApp('/photos/a')
    const editor = await openMasks(user)
    await addMask(user, editor, BRUSH)
    expect(names(editor)).toEqual([named(BRUSH, 1)])
    expect(within(editor).getByText(m.edit_brush_about())).toBeTruthy()
    // There is nothing to erase, to change or to undo yet.
    expect(within(editor).queryByRole('button', { name: m.edit_brush_erase() })).toBeNull()
    expect(within(editor).queryByRole('slider', { name: m.edit_exposure() })).toBeNull()

    paint(editor, [0.2, 0.2], [0.3, 0.2], [0.4, 0.2])
    expect(names(editor)).toEqual([named(BRUSH, 1)])
    expect(within(editor).queryByText(m.edit_brush_about())).toBeNull()
    expect(pressed(editor, m.edit_mask_area())).toBe('true')
    await user.click(within(editor).getByRole('button', { name: m.edit_brush_erase() }))
    paint(editor, [0.3, 0.2])

    const { edit, steps } = await saved(user, editor, calls)
    const [first, second] = edit.masks?.[0].strokes ?? []
    expect(first.radius).toBeCloseTo(RADIUS, 4)
    expect(first).toEqual({
      radius: first.radius,
      softness: 50,
      points: [
        [expect.closeTo(0.2, 2), expect.closeTo(0.2, 2)],
        [expect.closeTo(0.4, 2), expect.closeTo(0.2, 2)],
      ],
    })
    expect(second).toEqual({
      radius: first.radius,
      softness: 50,
      erases: true,
      points: [[expect.closeTo(0.3, 2), expect.closeTo(0.2, 2)]],
    })
    expect(steps?.map((step) => step.edit.masks?.[0].strokes?.length)).toEqual([1, 2])
  })

  it('that has not painted leaves no mask, and one that is undone begins anew', async () => {
    const calls = api(withMasks(line))
    const { user } = renderApp('/photos/a')
    const editor = await openMasks(user)
    await addMask(user, editor, BRUSH)
    expect(current(editor)).toBe(named(BRUSH, 1))
    paint(editor, [0.2, 0.2])
    await user.keyboard('x{Control>}z{/Control}')
    expect(current(editor)).toBe(named(BRUSH, 1))
    expect(within(editor).getByText(m.edit_brush_about())).toBeTruthy()
    paint(editor, [0.3, 0.3])
    expect(pressed(editor, m.edit_brush_paint())).toBe('true')
    await user.keyboard('{Control>}z{/Control}')
    await user.click(within(editor).getByRole('button', { name: new RegExp(`^${named(m.edit_mask_gradient(), 1)}`) }))
    expect(names(editor)).toHaveLength(1)
    expect(layerOf(editor)).toBeNull()
    await user.click(within(editor).getByRole('button', { name: m.edit_mask_invert() }))
    expect((await saved(user, editor, calls)).edit.masks).toEqual([{ ...line, inverted: true }])
  })

  it('goes over a gradient when it is taken, whose handles go meanwhile', async () => {
    const calls = api(withMasks(line))
    const { user } = renderApp('/photos/a')
    const editor = await openMasks(user)
    const handles = () => within(editor).queryAllByRole('slider', { name: m.edit_mask_move() })
    expect(brushOf(editor)).toBeNull()
    await user.keyboard('b')
    expect(pressed(editor, m.edit_brush())).toBe('true')
    expect(handles()).toHaveLength(0)
    await user.keyboard('x')
    paint(editor, [0.5, 0.2], [0.6, 0.3])
    await user.keyboard('b')
    expect(brushOf(editor)).toBeNull()
    expect(handles()).toHaveLength(1)
    const [{ gradient, strokes }] = (await saved(user, editor, calls)).edit.masks ?? []
    expect(gradient).toEqual(line.gradient)
    expect(strokes).toHaveLength(1)
    expect(strokes?.[0].erases).toBe(true)
  })

  it('has a size on the screen, so it is finer on an enlarged photo', async () => {
    // Nothing glides, so the photo is as large as asked for at once.
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query.includes('reduced-motion'),
      addEventListener: () => {},
      removeEventListener: () => {},
    }))
    const calls = api(withMasks({ strokes: [dab] }))
    const { user } = renderApp('/photos/a')
    const editor = await openMasks(user)
    paint(editor, [0.5, 0.3])
    await user.keyboard('++')
    paint(editor, [0.5, 1 / 3])
    await user.keyboard('0..,')
    paint(editor, [0.5, 0.3])
    const [size] = amount(editor, m.edit_brush_size())
    expect(size.value).toBe('55')
    const strokes = (await saved(user, editor, calls)).edit.masks?.[0].strokes ?? []
    const [, plain, close, larger] = strokes.map(({ radius }) => radius)
    expect(plain).toBeCloseTo(RADIUS, 4)
    expect(close).toBeCloseTo(RADIUS / 4, 4)
    expect(larger).toBeCloseTo(RADIUS * 100 ** 0.05, 4)
  })

  it('drops the stroke that was only the first of two fingers', async () => {
    const calls = api(withMasks({ strokes: [dab] }))
    const { user } = renderApp('/photos/a')
    const editor = await openMasks(user)
    const layer = paper(editor)
    // Later than 300 ms the second finger takes nothing back, and a busy machine may take that long.
    const clock = vi.spyOn(performance, 'now').mockReturnValue(performance.now())
    fireEvent.pointerDown(layer, finger(1, [0.4, 0.3]))
    fireEvent.pointerMove(layer, finger(1, [0.42, 0.3]))
    fireEvent.pointerDown(layer, finger(2, [0.6, 0.3]))
    fireEvent.lostPointerCapture(layer, finger(1, [0.42, 0.3]))
    clock.mockRestore()
    fireEvent.pointerUp(layer, finger(1, [0.42, 0.3]))
    fireEvent.pointerUp(layer, finger(2, [0.6, 0.3]))
    expect(within(editor).getByRole('button', { name: m.edit_undo() }).getAttribute('aria-disabled')).toBe('true')
    paint(editor, [0.1, 0.1])
    expect((await saved(user, editor, calls)).edit.masks?.[0].strokes).toHaveLength(2)
  })

  it('says when no further stroke fits, and paints none', async () => {
    api(withMasks({ strokes: Array.from({ length: MAX_STROKES - 1 }, () => dab) }))
    const { user } = renderApp('/photos/a')
    const editor = await openMasks(user)
    const chosen = settingsFor(editor, named(BRUSH, 1))
    expect(within(chosen).queryByRole('alert')).toBeNull()
    paint(editor, [0.2, 0.2])
    expect(within(chosen).getByRole('alert').textContent).toBe(m.edit_brush_full())
    paint(editor, [0.4, 0.2])
    await user.keyboard('{Control>}z{/Control}')
    expect(within(chosen).queryByRole('alert')).toBeNull()
    expect(within(editor).getByRole('button', { name: m.edit_undo() }).getAttribute('aria-disabled')).toBe('true')
  })

  it('is reached by key where there is no mask yet', async () => {
    api()
    const { user } = renderApp('/photos/a')
    const editor = await openMasks(user)
    await user.keyboard('b')
    expect(current(editor)).toBe(named(BRUSH, 1))
    expect(layerOf(editor)).toBeTruthy()
    await user.keyboard('?')
    expect(await screen.findByText(m.edit_brush_switch())).toBeTruthy()
  })
})
