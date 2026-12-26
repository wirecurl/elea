import { useQuery } from '@tanstack/react-query'
import { createFileRoute } from '@tanstack/react-router'
import { GalleryVerticalEndIcon } from 'lucide-react'

import { COVER_GRID, CoverCard } from '@/components/cover-card'
import { HeaderActions } from '@/components/header-actions'
import { LibraryFilter } from '@/components/library-filter'
import { LoadError } from '@/components/load-error'
import { PagePlaceholder } from '@/components/page-placeholder'
import { usePinEntries } from '@/components/pins/use-pin-entries'
import { usePinned } from '@/components/pins/use-pinned'
import { Thumbnail } from '@/components/timeline/thumbnail'
import { Skeleton } from '@/components/ui/skeleton'
import { collectionProgressQuery, collectionsQuery } from '@/lib/api/endpoints'
import { collectionName, inGroups } from '@/lib/collections'
import { formatCount } from '@/lib/format'
import { isUnfinished, recognitionNotes } from '@/lib/recognition'
import { keepScope } from '@/lib/library-scope'
import { validatePhotosSearch } from '@/lib/timeline/views'
import { m } from '@/paraglide/messages'

export const Route = createFileRoute('/_app/collections/')({
  staticData: { title: m.nav_collections },
  validateSearch: validatePhotosSearch,
  search: { middlewares: [keepScope] },
  component: Collections,
})

function Collections() {
  const scope = Route.useSearch({ select: (search) => search.scope ?? 'all' })
  const collections = useQuery(collectionsQuery(scope))
  const recognition = useQuery(collectionProgressQuery(scope))
  const pinned = usePinned(scope)
  const pinEntries = usePinEntries()
  const progress = recognition.data
  const groups = inGroups(collections.data ?? [], {
    unfinished: progress !== undefined && [progress.contents, progress.qrCodes].some(isUnfinished),
  })

  let content
  if (collections.isError) {
    content = <LoadError error={collections.error} onRetry={() => void collections.refetch()} />
  } else if (collections.isPending || pinned.pending || (collections.data.length === 0 && recognition.isPending)) {
    content = (
      <div role="status" aria-label={m.ui_loading()} className={COVER_GRID}>
        {[0, 1, 2, 3].map((index) => (
          <Skeleton key={index} className="aspect-square rounded-2xl" />
        ))}
      </div>
    )
  } else if (groups.length === 0) {
    content = (
      <PagePlaceholder
        icon={GalleryVerticalEndIcon}
        title={m.collections_empty_title()}
        description={m.collections_empty_description()}
      />
    )
  } else {
    content = groups.map((group) => (
      <section key={group.key} aria-label={group.name} className="flex flex-col gap-3">
        <div>
          <h2 className="text-headline">{group.name}</h2>
          {group.key === 'content' &&
            progress &&
            recognitionNotes(progress).map((note) => (
              <p key={note} className="text-sm text-muted-foreground">
                {note}
              </p>
            ))}
        </div>
        {group.collections.length > 0 && (
          <ul className={COVER_GRID}>
            {group.collections.map(({ collection, assetCount, coverAssetId, coverThumbhash }) => (
              <CoverCard
                key={collection}
                link={{ to: '/collections/$collectionId', params: { collectionId: collection } }}
                picture={<Thumbnail id={coverAssetId} version={coverThumbhash} lazy />}
                name={collectionName(collection)}
                detail={m.timeline_count({ count: assetCount, shown: formatCount(assetCount) })}
                groups={[pinEntries({ kind: 'collection', collection })]}
              />
            ))}
          </ul>
        )}
      </section>
    ))
  }

  return (
    <div className="flex flex-1 flex-col gap-6 pt-1">
      <HeaderActions>
        <LibraryFilter scope={scope} />
      </HeaderActions>
      {!pinned.pending && pinned.cards.length > 0 && (
        <section aria-label={m.collections_pinned()} className="flex flex-col gap-3">
          <h2 className="text-headline">{m.collections_pinned()}</h2>
          <ul ref={pinned.list} className={COVER_GRID}>
            {pinned.cards.map(({ key, ...card }) => (
              <CoverCard key={key} {...card} />
            ))}
          </ul>
        </section>
      )}
      {content}
    </div>
  )
}
