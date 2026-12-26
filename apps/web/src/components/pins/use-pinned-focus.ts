import { type RefObject, useEffect, useRef } from 'react'

/**
 * Keeps the keyboard focus near once something is done with a pinned card, as the browser drops it with a card that is
 * moved or taken away: it goes to the menu button of the card, else of the one after it or before it, else to the
 * heading of the page. `list` holds the cards in the order of `keys`; the result is to be told which card it is, and
 * undefined when nothing comes of it.
 */
export function usePinnedFocus(list: RefObject<HTMLElement | null>, keys: string[]) {
  const wanted = useRef<string[]>(undefined)
  const order = keys.join('\n')

  useEffect(() => {
    const now = order.split('\n')
    const key = wanted.current?.find((each) => now.includes(each))
    const acted = wanted.current !== undefined
    wanted.current = undefined
    const { activeElement } = document
    const isLost = !activeElement || activeElement === document.body || activeElement.closest('[role="menu"]') !== null
    if (!acted || !isLost) return
    const card = key === undefined ? undefined : list.current?.children[now.indexOf(key)]
    const target = card?.querySelector('button') ?? document.querySelector<HTMLElement>('#main h1')
    target?.focus()
  }, [list, order])

  return (key: string | undefined) => {
    if (key === undefined) {
      wanted.current = undefined
      return
    }
    const at = keys.indexOf(key)
    wanted.current = [...keys.slice(at), ...keys.slice(0, at).reverse()]
  }
}
