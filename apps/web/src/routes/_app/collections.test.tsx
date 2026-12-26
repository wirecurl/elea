import { act, cleanup, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type {
  Collection,
  CollectionProgress,
  CollectionSummary,
  Pin,
  PersonSummary,
  PlaceSummary,
  RecognitionState,
} from '@/lib/api/schema.gen'
import { formatMonth } from '@/lib/format'
import { m } from '@/paraglide/messages'
import { baseLocale, setLocale } from '@/paraglide/runtime'
import { albumOf } from '@/test/albums'
import { apiError, applied, commandsIn, json, mockApi } from '@/test/api'
import { chooseLibrary, me, renderApp, shellApi } from '@/test/app'
import { bucket, detail, entry, personal, shared, withLayoutWidth } from '@/test/timeline'

let restoreWidth: () => void

beforeEach(() => (restoreWidth = withLayoutWidth(1000)))

afterEach(() => {
  restoreWidth()
  vi.unstubAllGlobals()
  localStorage.clear()
  void setLocale(baseLocale, { reload: false })
})

const summary = (collection: Collection, assetCount: number, cover = 'a'): CollectionSummary => ({
  collection,
  assetCount,
  coverAssetId: cover,
  coverThumbhash: null,
})

const recognition = (state: RecognitionState, read: number, total: number) => ({ state, photos: { read, total } })
const recognised: CollectionProgress = {
  contents: recognition('complete', 3, 3),
  qrCodes: recognition('complete', 3, 3),
}
const progressOf = (progress: Partial<CollectionProgress>) => ({
  'GET /api/collections/progress?scope=all': () => json(200, { ...recognised, ...progress }),
})

const here = [entry('a', '2024-06', 20), entry('b', '2024-06', 10)]

function collectionsApi(overrides: Parameters<typeof mockApi>[0] = {}) {
  return mockApi({
    'GET /api/me': () => json(200, me),
    'GET /api/libraries': () => json(200, [personal]),
    ...shellApi(),
    'GET /api/collections?scope=all': () =>
      json(200, [summary('recentlyAdded', 1), summary('takenByMe', 3), summary('selfies', 2, 'b')]),
    ...progressOf({}),
    'GET /api/collections/progress?scope=shared': () => json(200, recognised),
    'GET /api/collections/progress?scope=personal': () => json(200, recognised),
    'GET /api/timeline/buckets?scope=all&collection=selfies': () => json(200, [bucket('2024-06', 2)]),
    'GET /api/timeline?scope=all&collection=selfies&month=2024-06&offset=0&limit=2000': () => json(200, here),
    'GET /api/assets/a': () => json(200, detail(here[0] ?? entry('a', '2024-06'))),
    'GET /api/assets/b': () => json(200, detail(here[1] ?? entry('b', '2024-06'))),
    ...overrides,
  })
}

const headings = () => screen.getAllByRole('heading', { level: 2 }).map((heading) => heading.textContent)
const tile = (id: string) => document.querySelector<HTMLElement>(`[data-asset-id="${id}"]`)

describe('collections', () => {
  it('shows those that hold something in groups, with their cover and count', async () => {
    collectionsApi()
    renderApp('/collections')

    const forYou = within(await screen.findByRole('region', { name: m.collections_for_you() }))
    expect(forYou.getAllByRole('link').map((link) => link.textContent)).toEqual([
      `${m.collection_recently_added()}${m.timeline_count({ count: 1, shown: '1' })}`,
      `${m.collection_taken_by_me()}${m.timeline_count({ count: 3, shown: '3' })}`,
    ])
    const types = within(screen.getByRole('region', { name: m.collections_media_types() }))
    const selfies = types.getByRole('link')
    expect(selfies.getAttribute('href')).toBe('/collections/selfies')
    expect(selfies.querySelector('img')?.getAttribute('src')).toBe('/api/assets/b/thumbnail')
    expect(headings()).toEqual([m.collections_for_you(), m.collections_media_types()])
  })

  it.each([
    ['takenByMe', m.collections_for_you],
    ['raw', m.collections_media_types],
    ['receipts', m.collections_content],
    ['qrCodes', m.collections_content],
  ] as const)('leaves out the heading of a group without any beside %s', async (collection, heading) => {
    collectionsApi({ 'GET /api/collections?scope=all': () => json(200, [summary(collection, 1)]) })
    renderApp('/collections')

    expect(await screen.findByRole('region', { name: heading() })).toBeTruthy()
    expect(headings()).toEqual([heading()])
  })

  it('explains itself while there is nothing', async () => {
    collectionsApi({ 'GET /api/collections?scope=all': () => json(200, []) })
    renderApp('/collections')

    expect(await screen.findByText(m.collections_empty_title())).toBeTruthy()
    expect(screen.getByText(m.collections_empty_description())).toBeTruthy()
  })

  it('offers to try again when they cannot be loaded', async () => {
    let fails = true
    collectionsApi({
      'GET /api/collections?scope=all': () =>
        fails ? json(400, { error: 'invalid_request', message: '' }) : json(200, [summary('raw', 1)]),
    })
    const { user } = renderApp('/collections')
    const again = await screen.findByRole('button', { name: m.error_retry() })
    fails = false
    await user.click(again)

    expect(await screen.findByText(m.collection_raw())).toBeTruthy()
  })

  it('opens one in the timeline grid, and its assets in a viewer over it', async () => {
    const calls = collectionsApi()
    const { router, user } = renderApp('/collections')

    await user.click(await screen.findByText(m.collection_selfies()))

    expect(await screen.findByRole('heading', { level: 2, name: m.collection_selfies() })).toBeTruthy()
    expect(router.state.location.pathname).toBe('/collections/selfies')
    expect(await screen.findByRole('heading', { level: 2, name: formatMonth('2024-06') })).toBeTruthy()
    expect(screen.getAllByText(m.timeline_count({ count: 2, shown: '2' })).length).toBeGreaterThan(0)
    await waitFor(() => expect(tile('b')).toBeTruthy())
    await user.click(tile('a') ?? document.body)
    await waitFor(() => expect(router.state.location.pathname).toBe('/collections/selfies/a'))
    await screen.findByRole('dialog')
    await user.keyboard('{ArrowRight}')
    await waitFor(() => expect(router.state.location.pathname).toBe('/collections/selfies/b'))
    await user.keyboard('{Escape}')
    await waitFor(() => expect(router.state.location.pathname).toBe('/collections/selfies'))
    expect(calls.map((call) => call.path)).not.toContain('/api/timeline/buckets?scope=all')

    await user.click(screen.getByRole('link', { name: m.collection_back() }))
    await waitFor(() => expect(router.state.location.pathname).toBe('/collections'))
  }, 10_000)

  it('keeps the library chosen from the list to the timeline of one', async () => {
    collectionsApi({
      'GET /api/libraries': () => json(200, [personal, shared]),
      'GET /api/collections?scope=shared': () => json(200, [summary('raw', 2)]),
      'GET /api/collections?scope=personal': () => json(200, []),
      'GET /api/timeline/buckets?scope=shared&collection=raw': () => json(200, []),
      'GET /api/timeline/buckets?scope=personal&collection=raw': () => json(200, []),
    })
    const { router, user } = renderApp('/collections?scope=shared')

    await user.click(await screen.findByText(m.collection_raw()))

    expect(await screen.findByText(m.collection_empty_title())).toBeTruthy()
    expect(router.state.location.search).toEqual({ scope: 'shared' })
    await chooseLibrary(user, m.library_shared(), m.library_personal())
    await waitFor(() => expect(router.state.location.search).toEqual({ scope: 'personal' }))
    expect(router.state.location.pathname).toBe('/collections/raw')
  })

  it.each([
    ['recentlyAdded', m.timeline_added],
    ['recentlyEdited', m.timeline_edited],
  ] as const)('says what the months of %s go by', async (collection, title) => {
    collectionsApi({
      [`GET /api/timeline/buckets?scope=all&collection=${collection}`]: () => json(200, [bucket('2026-02', 2)]),
      [`GET /api/timeline?scope=all&collection=${collection}&month=2026-02&offset=0&limit=2000`]: () => json(200, here),
    })
    renderApp(`/collections/${collection}`)

    expect(
      await screen.findByRole('heading', { level: 2, name: title({ month: formatMonth('2026-02') }) }),
    ).toBeTruthy()
  })

  it('asks the server where a photo is among those edited last', async () => {
    collectionsApi({
      'GET /api/timeline/buckets?scope=all&collection=recentlyEdited': () => json(200, [bucket('2026-02', 2)]),
      'GET /api/timeline/positions/a?scope=all&collection=recentlyEdited': () =>
        json(200, { month: '2026-02', index: 0 }),
      'GET /api/timeline?scope=all&collection=recentlyEdited&month=2026-02&offset=0&limit=2000': () => json(200, here),
    })
    const { router, user } = renderApp('/collections/recentlyEdited/a')
    await screen.findByRole('dialog')

    await waitFor(async () => {
      await user.keyboard('{ArrowRight}')
      expect(router.state.location.pathname).toBe('/collections/recentlyEdited/b')
    })
  })

  describe('of what photos show', () => {
    it('says how far looking at them is, once where that is the same for all', async () => {
      const working = recognition('working', 1200, 48_000)
      collectionsApi(progressOf({ contents: working, qrCodes: working }))
      renderApp('/collections')

      const content = within(await screen.findByRole('region', { name: m.collections_content() }))
      expect(content.getAllByText(/48,000/).map((note) => note.textContent)).toEqual([
        m.recognition_working({ read: '1,200', total: '48,000' }),
      ])
      expect(content.queryByRole('list')).toBeNull()
    })

    it('says it for the codes and the rest where they differ', async () => {
      collectionsApi({
        ...progressOf({ contents: recognition('off', 1, 3), qrCodes: recognition('unavailable', 0, 3) }),
        'GET /api/collections?scope=all': () => json(200, [summary('documents', 1)]),
      })
      renderApp('/collections')

      expect(await screen.findByText(m.recognition_of_contents({ note: m.recognition_off() }))).toBeTruthy()
      expect(screen.getByText(m.recognition_of_codes({ note: m.recognition_unavailable() }))).toBeTruthy()
      expect(screen.getByText(m.collection_documents())).toBeTruthy()
    })

    it('has nothing to say in a library without photos', async () => {
      collectionsApi({
        ...progressOf({ contents: recognition('off', 0, 0), qrCodes: recognition('complete', 0, 0) }),
        'GET /api/collections?scope=all': () => json(200, []),
      })
      renderApp('/collections')

      expect(await screen.findByText(m.collections_empty_title())).toBeTruthy()
      expect(screen.queryByText(m.recognition_off())).toBeNull()
    })

    const empty = { 'GET /api/timeline/buckets?scope=all&collection=receipts': () => json(200, []) }
    it.each([
      ['off', m.recognition_off],
      ['modelMissing', m.recognition_model_missing],
      ['unavailable', m.recognition_unavailable],
      ['working', () => m.recognition_working({ read: '2', total: '3' })],
    ] as const)('never says that there is nothing before all are looked at: %s', async (state, note) => {
      collectionsApi({ ...empty, ...progressOf({ contents: recognition(state, 2, 3) }) })
      renderApp('/collections/receipts')

      expect(await screen.findByText(m.collection_unfinished_title())).toBeTruthy()
      expect(screen.getByText(note())).toBeTruthy()
      expect(screen.queryByText(m.collection_empty_title())).toBeNull()
    })

    it('says that how far it is could not be loaded', async () => {
      collectionsApi({
        ...empty,
        'GET /api/collections/progress?scope=all': () => json(400, { error: 'invalid_request', message: '' }),
      })
      renderApp('/collections/receipts')

      expect(await screen.findByText(m.collection_unfinished_title())).toBeTruthy()
      expect(screen.getByText(m.recognition_unknown())).toBeTruthy()
    })

    it('says that there is nothing once all are looked at', async () => {
      collectionsApi(empty)
      renderApp('/collections/receipts')

      expect(await screen.findByText(m.collection_empty_title())).toBeTruthy()
    })

    it('says beside what was found that there may be more', async () => {
      collectionsApi({
        ...progressOf({ qrCodes: recognition('working', 2, 3) }),
        'GET /api/timeline/buckets?scope=all&collection=qrCodes': () => json(200, [bucket('2024-06', 2)]),
        'GET /api/timeline?scope=all&collection=qrCodes&month=2024-06&offset=0&limit=2000': () => json(200, here),
      })
      renderApp('/collections/qrCodes')

      expect(await screen.findByText(m.recognition_working({ read: '2', total: '3' }))).toBeTruthy()
      await waitFor(() => expect(tile('a')).toBeTruthy())
    })
  })

  describe('pinned things', () => {
    const videos: Pin = { kind: 'collection', collection: 'videos' }
    const raw: Pin = { kind: 'collection', collection: 'raw' }
    const summer: Pin = { kind: 'album', albumId: 'summer' }
    const mia: Pin = { kind: 'person', personId: 'mia' }
    const basel: Pin = { kind: 'place', placeId: 7 }
    const pinned = (pins: Pin[]) => ({ 'GET /api/pins': () => json(200, pins) })
    const person: PersonSummary = {
      id: 'mia',
      libraryId: personal.id,
      name: 'Mia',
      hidden: false,
      coverFaceId: 'face',
      photoCount: 4,
    }
    const place: PlaceSummary = {
      place: { id: 7, city: 'Basel', region: null, countryCode: 'CH', latitude: 47.5, longitude: 7.5 },
      assetCount: 5,
      coverAssetId: 'b',
    }
    const lists = {
      'GET /api/collections?scope=all': () => json(200, [summary('videos', 2), summary('selfies', 1)]),
      'GET /api/albums': () => json(200, [albumOf({ id: 'summer', name: 'Summer', assetCount: 3, coverAssetId: 'c' })]),
      'GET /api/people?scope=all': () => json(200, { people: [person], unnamed: 0 }),
      'GET /api/places?scope=all': () => json(200, [place]),
      'GET /api/timeline/buckets?scope=all&view=favourites': () =>
        json(200, [bucket('2024-06', 2), bucket('2024-05', 1)]),
      'POST /api/commands': applied,
    }
    const section = async () => within(await screen.findByRole('region', { name: m.collections_pinned() }))
    const names = (of: Awaited<ReturnType<typeof section>>) =>
      of.getAllByRole('link').map((link) => link.getAttribute('href'))

    it('stand at the top in the order of the user, with the names and pictures the lists give them', async () => {
      collectionsApi({ ...lists, ...pinned([mia, { kind: 'favourites' }, basel, summer, raw, { kind: 'places' }]) })
      renderApp('/collections')

      const cards = (await section()).getAllByRole('link')
      const count = (of: number) => m.timeline_count({ count: of, shown: String(of) })
      expect(cards.map((card) => [card.getAttribute('href'), card.textContent])).toEqual([
        ['/people/mia', `Mia${m.person_photos({ count: 4, shown: '4' })}`],
        ['/favourites', `${m.nav_favourites()}${count(3)}`],
        ['/places/7', `Basel${count(5)}`],
        ['/albums/summer', `Summer${count(3)}`],
        ['/collections/raw', `${m.collection_raw()}${count(0)}`],
        ['/places', `${m.nav_places()}${m.pin_places({ count: 1, shown: '1' })}`],
      ])
      expect(cards.map((card) => card.querySelector('img')?.getAttribute('src') ?? null)).toEqual([
        '/api/faces/face/thumbnail',
        null,
        '/api/assets/b/thumbnail',
        '/api/assets/c/thumbnail',
        null,
        null,
      ])
      expect(headings()).toEqual([m.collections_pinned(), m.collections_media_types()])
    })

    it('leave out what the lists do not tell, and the heading with the last of them', async () => {
      const gone: Pin[] = [
        { kind: 'album', albumId: 'other' },
        { kind: 'person', personId: 'other' },
        { kind: 'place', placeId: 8 },
      ]
      collectionsApi({ ...lists, ...pinned([...gone, videos]) })
      renderApp('/collections')
      expect(names(await section())).toEqual(['/collections/videos'])
      cleanup()

      collectionsApi({
        ...lists,
        'GET /api/people?scope=all': () => json(200, { people: [{ ...person, hidden: true }], unnamed: 0 }),
        ...pinned([...gone, mia]),
      })
      renderApp('/collections')
      expect(await screen.findByRole('region', { name: m.collections_media_types() })).toBeTruthy()
      expect(headings()).toEqual([m.collections_media_types()])
    })

    it('show even where there is no collection', async () => {
      collectionsApi({ ...lists, 'GET /api/collections?scope=all': () => json(200, []), ...pinned([summer]) })
      renderApp('/collections')

      expect(names(await section())).toEqual(['/albums/summer'])
      expect(screen.getByText(m.collections_empty_title())).toBeTruthy()
    })

    it('leave the page as it is when they cannot be loaded', async () => {
      collectionsApi({ ...lists, 'GET /api/pins': () => apiError(400, 'invalid_request') })
      renderApp('/collections')

      expect(await screen.findByText(m.collection_videos())).toBeTruthy()
      expect(screen.queryByRole('button', { name: m.card_actions({ name: m.collection_videos() }) })).toBeNull()
      expect(headings()).toEqual([m.collections_media_types()])
    })

    it('come and go by the menu of a card, at once', async () => {
      let pins: Pin[] = []
      const calls = collectionsApi({ ...lists, 'GET /api/pins': () => json(200, pins) })
      const { user } = renderApp('/collections')
      const menu = m.card_actions({ name: m.collection_videos() })

      await user.click(await screen.findByRole('button', { name: menu }))
      pins = [videos]
      await user.click(await screen.findByRole('menuitem', { name: m.pin_add() }))
      expect(names(await section())).toEqual(['/collections/videos'])
      expect(await screen.findByText(m.pin_added())).toBeTruthy()

      await user.click((await section()).getByRole('button', { name: menu }))
      pins = []
      await user.click(await screen.findByRole('menuitem', { name: m.pin_remove() }))
      await waitFor(() => expect(screen.queryByRole('region', { name: m.collections_pinned() })).toBeNull())
      expect(commandsIn(calls)).toEqual([
        { type: 'pin', pin: videos },
        { type: 'unpin', pin: videos },
      ])
    })

    it('say why one more cannot be pinned', async () => {
      collectionsApi({ ...lists, 'POST /api/commands': () => apiError(409, 'too_many_pins') })
      const { user } = renderApp('/collections')

      await user.click(await screen.findByRole('button', { name: m.card_actions({ name: m.collection_videos() }) }))
      await user.click(await screen.findByRole('menuitem', { name: m.pin_add() }))

      expect(await screen.findByText(m.error_too_many_pins())).toBeTruthy()
      await waitFor(() => expect(headings()).toEqual([m.collections_media_types()]))
    })

    it('move past those that show, one at a time', async () => {
      let pins: Pin[] = [videos, { kind: 'album', albumId: 'other' }, summer, basel]
      const calls = collectionsApi({ ...lists, 'GET /api/pins': () => json(200, pins) })
      const { user } = renderApp('/collections')
      const open = async (name: string) => {
        await user.click((await section()).getByRole('button', { name: m.card_actions({ name }) }))
        return (await screen.findAllByRole('menuitem')).map((item) => item.textContent)
      }

      expect(await open('Summer')).toEqual([m.pin_forward(), m.pin_back(), m.pin_remove()])
      pins = [summer, videos, basel]
      await user.click(screen.getByRole('menuitem', { name: m.pin_forward() }))
      await waitFor(async () =>
        expect(names(await section())).toEqual(['/albums/summer', '/collections/videos', '/places/7']),
      )

      expect(await open('Summer')).toEqual([m.pin_back(), m.pin_remove()])
      pins = [videos, summer, basel]
      await user.click(screen.getByRole('menuitem', { name: m.pin_back() }))
      await waitFor(async () =>
        expect(names(await section())).toEqual(['/collections/videos', '/albums/summer', '/places/7']),
      )

      expect(await open('Summer')).toHaveLength(3)
      pins = [videos, basel, summer]
      await user.click(screen.getByRole('menuitem', { name: m.pin_back() }))
      await waitFor(async () =>
        expect(names(await section())).toEqual(['/collections/videos', '/places/7', '/albums/summer']),
      )
      expect(await open('Summer')).toEqual([m.pin_forward(), m.pin_remove()])
      expect(commandsIn(calls)).toEqual([
        { type: 'movePin', pin: summer, before: videos },
        { type: 'movePin', pin: summer, before: basel },
        { type: 'movePin', pin: summer },
      ])
    })

    describe('and the keyboard focus', () => {
      const all = [videos, summer, basel]
      const group = () => screen.queryByRole('region', { name: m.collections_pinned() })
      const cards = () => {
        const shown = group()
        return shown ? names(within(shown)).map((href) => href?.split('/')[1]) : []
      }
      const menuOf = async (name: string) => (await section()).getByRole('button', { name: m.card_actions({ name }) })

      /** Chooses `entry` in the menu of the card of `name` by the keyboard alone. */
      const choose = async (name: string, entry: string, api: Parameters<typeof mockApi>[0]) => {
        collectionsApi({ ...lists, ...api })
        const { user } = renderApp('/collections')
        const button = await menuOf(name)
        act(() => button.focus())
        await user.keyboard('{Enter}')
        const item = await screen.findByRole('menuitem', { name: entry })
        act(() => item.focus())
        await user.keyboard('{Enter}')
        await waitFor(() => expect(screen.queryByRole('menu')).toBeNull())
      }

      /** What the server answers with once it is told to, so after the menu is gone. */
      const waiting = () => {
        let answer = (): void => undefined
        const told = new Promise<void>((resolve) => (answer = resolve))
        return { told, answer }
      }

      it.each([
        ['with the card that moves forward', all, 'Summer', m.pin_forward, [summer, videos, basel], 'Summer'],
        ['with the card that moves back', all, 'Summer', m.pin_back, [videos, basel, summer], 'Summer'],
        ['to the card after the one unpinned', all, 'Summer', m.pin_remove, [videos, basel], 'Basel'],
        ['to the card before the last one', all, 'Basel', m.pin_remove, [videos, summer], 'Summer'],
        ['to the title of the page after the only one', [basel], 'Basel', m.pin_remove, [], undefined],
      ] as const)('goes %s', async (_where, before, name, entry, after, next) => {
        let pins: readonly Pin[] = before
        const { told, answer } = waiting()
        await choose(name, entry(), {
          'GET /api/pins': () => json(200, pins),
          'POST /api/commands': async (call) => {
            await told
            pins = after
            return applied(call)
          },
        })
        answer()

        await waitFor(() => expect(cards()).toEqual(after.map(({ kind }) => `${kind}s`)))
        await waitFor(async () => {
          const target = next === undefined ? screen.getByRole('heading', { level: 1 }) : await menuOf(next)
          expect(document.activeElement).toBe(target)
        })
      })

      it('stays on the card when the server refuses', async () => {
        await choose('Summer', m.pin_back(), {
          ...pinned(all),
          'POST /api/commands': () => apiError(400, 'invalid_request'),
        })

        expect(await screen.findByText(m.error_invalid_request())).toBeTruthy()
        expect(document.activeElement).toBe(await menuOf('Summer'))
      })

      it('stays where the user went before the server answered', async () => {
        const { told, answer } = waiting()
        let pins = all
        await choose('Summer', m.pin_remove(), {
          'GET /api/pins': () => json(200, pins),
          'POST /api/commands': async (call) => {
            await told
            pins = [videos, basel]
            return applied(call)
          },
        })
        const elsewhere = await menuOf('Videos')
        act(() => elsewhere.focus())
        answer()

        await waitFor(() => expect(cards()).toHaveLength(2))
        expect(document.activeElement).toBe(elsewhere)
      })
    })

    it('are pinned from the page of a collection as well', async () => {
      let pins: Pin[] = []
      const calls = collectionsApi({ ...lists, 'GET /api/pins': () => json(200, pins) })
      const { user } = renderApp('/collections/selfies')

      const button = await screen.findByRole('button', { name: m.pin_add() })
      pins = [{ kind: 'collection', collection: 'selfies' }]
      await user.click(button)

      expect(await screen.findByRole('button', { name: m.pin_remove() })).toBeTruthy()
      expect(commandsIn(calls)).toEqual([{ type: 'pin', pin: { kind: 'collection', collection: 'selfies' } }])
    })
  })

  it('says an address that names no collection leads nowhere', async () => {
    collectionsApi()
    for (const path of ['/collections/pets', '/collections/Selfies', '/collections/toString']) {
      renderApp(path)
      expect(await screen.findByText(m.collection_not_found_title())).toBeTruthy()
      cleanup()
    }
  })
})
