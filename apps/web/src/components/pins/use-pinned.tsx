import { useQuery } from '@tanstack/react-query'
import type { LinkProps } from '@tanstack/react-router'
import {
  ArrowLeftIcon,
  ArrowRightIcon,
  GalleryVerticalEndIcon,
  HeartIcon,
  type LucideIcon,
  MapPinIcon,
  SquareLibraryIcon,
  UserIcon,
} from 'lucide-react'
import { type ReactNode, type RefObject, useRef } from 'react'

import { Thumbnail } from '@/components/timeline/thumbnail'
import { coverUrl } from '@/lib/albums'
import {
  albumsQuery,
  collectionsQuery,
  faceUrl,
  peopleQuery,
  pinsQuery,
  placesQuery,
  timelineBucketsQuery,
} from '@/lib/api/endpoints'
import type { Command, Pin, TimelineScope } from '@/lib/api/schema.gen'
import { collectionName } from '@/lib/collections'
import { useCommand } from '@/lib/commands/use-command'
import type { ActionEntry, EntryGroups } from '@/lib/entries'
import { formatCity, formatCount } from '@/lib/format'
import { personName, photoCount } from '@/lib/people'
import { pinKey } from '@/lib/pins'
import { m } from '@/paraglide/messages'

import { tellUnpinned, unpinEntry } from './use-pin-entries'
import { usePinnedFocus } from './use-pinned-focus'

interface Shown {
  link: LinkProps
  picture: ReactNode
  name: string
  detail?: string
}

/** A pin with what stands on its card and what can be done with it. */
export interface PinnedCard extends Shown {
  key: string
  groups: EntryGroups
}

const items = (count: number) => m.timeline_count({ count, shown: formatCount(count) })
const icon = (Icon: LucideIcon) => <Icon aria-hidden className="size-10" />
const image = (url: string) => (
  <img src={url} alt="" loading="lazy" decoding="async" draggable={false} className="size-full object-cover" />
)

/**
 * What the user pinned, as far as the libraries of the scope show it. A name and a picture come from the same lists as
 * everywhere else, so what the user may not see has none. The `list` is the element that holds the cards.
 */
export function usePinned(scope: TimelineScope): {
  pending: boolean
  list: RefObject<HTMLUListElement | null>
  cards: PinnedCard[]
} {
  const pins = useQuery(pinsQuery)
  const command = useCommand()
  const has = (...kinds: Pin['kind'][]) => pins.data?.some(({ kind }) => kinds.includes(kind)) ?? false
  const collections = useQuery({ ...collectionsQuery(scope), enabled: has('collection') })
  const albums = useQuery({ ...albumsQuery, enabled: has('album') })
  const people = useQuery({ ...peopleQuery(scope), enabled: has('person') })
  const places = useQuery({ ...placesQuery(scope), enabled: has('place', 'places') })
  const favourites = useQuery({ ...timelineBucketsQuery({ view: 'favourites', scope }), enabled: has('favourites') })

  const shown = (pin: Pin): Shown | undefined => {
    switch (pin.kind) {
      case 'favourites': {
        const count = favourites.data?.reduce((sum, bucket) => sum + bucket.count, 0)
        return {
          link: { to: '/favourites' },
          picture: icon(HeartIcon),
          name: m.nav_favourites(),
          detail: count === undefined ? undefined : items(count),
        }
      }
      case 'places':
        return {
          link: { to: '/places' },
          picture: icon(MapPinIcon),
          name: m.nav_places(),
          detail: places.data && m.pin_places({ count: places.data.length, shown: formatCount(places.data.length) }),
        }
      case 'collection': {
        const summary = collections.data?.find(({ collection }) => collection === pin.collection)
        return {
          link: { to: '/collections/$collectionId', params: { collectionId: pin.collection } },
          picture: summary ? (
            <Thumbnail id={summary.coverAssetId} version={summary.coverThumbhash} lazy />
          ) : (
            icon(GalleryVerticalEndIcon)
          ),
          name: collectionName(pin.collection),
          detail: collections.data && items(summary?.assetCount ?? 0),
        }
      }
      case 'album': {
        const album = albums.data?.find(({ id }) => id === pin.albumId)
        if (!album) return undefined
        const cover = coverUrl(album)
        return {
          link: { to: '/albums/$albumId', params: { albumId: album.id } },
          picture: cover === undefined ? icon(SquareLibraryIcon) : image(cover),
          name: album.name,
          detail: items(album.assetCount),
        }
      }
      case 'person': {
        const person = people.data?.people.find(({ id }) => id === pin.personId)
        if (!person || person.hidden) return undefined
        return {
          link: { to: '/people/$personId', params: { personId: person.id } },
          picture: person.coverFaceId == null ? icon(UserIcon) : image(faceUrl(person.coverFaceId)),
          name: personName(person),
          detail: photoCount(person),
        }
      }
      case 'place': {
        const summary = places.data?.find(({ place }) => place.id === pin.placeId)
        return (
          summary && {
            link: { to: '/places/$placeId', params: { placeId: String(pin.placeId) } },
            picture: <Thumbnail id={summary.coverAssetId} version={summary.coverThumbhash} lazy />,
            name: formatCity(summary.place),
            detail: items(summary.assetCount),
          }
        )
      }
    }
  }

  const seen = (pins.data ?? []).flatMap((pin) => {
    const card = shown(pin)
    return card ? [{ pin, card }] : []
  })
  const list = useRef<HTMLUListElement>(null)
  const keepFocus = usePinnedFocus(
    list,
    seen.map(({ pin }) => pinKey(pin)),
  )
  const act = (pin: Pin, change: Command, onSuccess?: () => void) => {
    keepFocus(pinKey(pin))
    command.mutate(change, { onSuccess, onError: () => keepFocus(undefined) })
  }
  const move = (key: string, label: string, Icon: LucideIcon, pin: Pin, before: Pin | undefined): ActionEntry => ({
    key,
    label,
    icon: Icon,
    run: () => act(pin, { type: 'movePin', pin, before }),
  })
  return {
    pending: pins.isPending || [collections, albums, people, places, favourites].some((list) => list.isLoading),
    list,
    cards: seen.map(({ pin, card }, index) => ({
      ...card,
      key: pinKey(pin),
      groups: [
        [
          ...(index > 0 ? [move('forward', m.pin_forward(), ArrowLeftIcon, pin, seen[index - 1]?.pin)] : []),
          ...(index < seen.length - 1 ? [move('back', m.pin_back(), ArrowRightIcon, pin, seen[index + 2]?.pin)] : []),
        ],
        [unpinEntry(() => act(pin, { type: 'unpin', pin }, tellUnpinned))],
      ],
    })),
  }
}
