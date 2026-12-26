import { useQuery } from '@tanstack/react-query'
import { createFileRoute, Link } from '@tanstack/react-router'
import { cn } from 'cn'
import { PlusIcon, SquareLibraryIcon, TriangleAlertIcon, UsersIcon, ZapIcon } from 'lucide-react'

import { AlbumContextMenu } from '@/components/albums/album-context-menu'
import { AlbumMenu } from '@/components/albums/album-menu'
import { useAlbumActions } from '@/components/albums/use-album-actions'
import { useAlbumDrop } from '@/components/albums/use-album-drop'
import { useNewAlbum } from '@/components/albums/use-new-album'
import { CARD_MENU } from '@/components/cover-card'
import { EntryMenu } from '@/components/entry-menus'
import { LoadError } from '@/components/load-error'
import { PagePlaceholder } from '@/components/page-placeholder'
import { SortMenu } from '@/components/sort-menu'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { useAlbumsOrder } from '@/hooks/use-orders'
import { coverUrl, sharedLine, sortedAlbums } from '@/lib/albums'
import { albumsQuery } from '@/lib/api/endpoints'
import type { Album } from '@/lib/api/schema.gen'
import { formatCount } from '@/lib/format'
import { m } from '@/paraglide/messages'

export const Route = createFileRoute('/_app/albums/')({
  staticData: { title: m.nav_albums },
  component: Albums,
})

const GRID = 'grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 lg:grid-cols-4 2xl:grid-cols-6'

function Albums() {
  const albums = useQuery(albumsQuery)
  const newAlbum = useNewAlbum()
  const [order, setOrder] = useAlbumsOrder()

  let content
  if (albums.isError) {
    content = <LoadError error={albums.error} onRetry={() => void albums.refetch()} />
  } else if (albums.isPending) {
    content = (
      <div role="status" aria-label={m.ui_loading()} className={GRID}>
        {[0, 1, 2, 3].map((index) => (
          <Skeleton key={index} className="aspect-square rounded-2xl" />
        ))}
      </div>
    )
  } else if (albums.data.length === 0) {
    content = (
      <PagePlaceholder
        icon={SquareLibraryIcon}
        title={m.albums_empty_title()}
        description={m.albums_empty_description()}
        action={<Button onClick={newAlbum.byHand.run}>{m.album_new()}</Button>}
      />
    )
  } else {
    content = (
      <ul className={GRID}>
        {sortedAlbums(albums.data, order).map((album) => (
          <AlbumCard key={album.id} album={album} />
        ))}
      </ul>
    )
  }

  return (
    <div className="flex flex-1 flex-col gap-4 pt-1">
      <div className="flex justify-end gap-1">
        {albums.data && albums.data.length > 1 && (
          <SortMenu
            items={[
              { value: 'created', label: m.sort_albums_created() },
              { value: 'name', label: m.sort_albums_name() },
              { value: 'newest', label: m.sort_albums_newest() },
            ]}
            value={order}
            onChange={setOrder}
          />
        )}
        <EntryMenu label={m.albums_add()} icon={PlusIcon} groups={[[newAlbum.byHand, newAlbum.smart]]} />
      </div>
      {content}
      {newAlbum.dialogs}
    </div>
  )
}

function AlbumCard({ album }: { album: Album }) {
  const actions = useAlbumActions(album)
  const drop = useAlbumDrop(album)
  const cover = coverUrl(album)
  const shared = sharedLine(album)
  return (
    <>
      <AlbumContextMenu actions={actions} render={<li className="group relative" {...drop.handlers} />}>
        <Link
          to="/albums/$albumId"
          params={{ albumId: album.id }}
          className="flex flex-col gap-2 rounded-2xl outline-none focus-visible:ring-3 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
        >
          <span
            className={cn(
              'flex aspect-square items-center justify-center overflow-hidden rounded-2xl bg-muted',
              drop.over && 'ring-3 ring-primary ring-offset-2 ring-offset-background',
            )}
          >
            {cover !== undefined ? (
              <img
                src={cover}
                alt=""
                loading="lazy"
                decoding="async"
                draggable={false}
                className="size-full object-cover"
              />
            ) : (
              <SquareLibraryIcon aria-hidden className="size-10 text-muted-foreground" />
            )}
          </span>
          <span className="flex min-w-0 flex-col px-1">
            <span className="truncate font-medium">{album.name}</span>
            <span className="flex items-center gap-1.5 text-sm text-muted-foreground">
              {album.smart && <ZapIcon role="img" aria-label={m.smart_album()} className="size-3.5 shrink-0" />}
              {m.timeline_count({ count: album.assetCount, shown: formatCount(album.assetCount) })}
            </span>
            {album.criteriaGone && (
              <span className="flex items-center gap-1.5 text-sm text-muted-foreground">
                <TriangleAlertIcon aria-hidden className="size-3.5 shrink-0" />
                <span className="truncate">{m.smart_gone_mark()}</span>
              </span>
            )}
            {shared !== undefined && (
              <span className="flex items-center gap-1.5 text-sm text-muted-foreground">
                <UsersIcon aria-hidden className="size-3.5 shrink-0" />
                <span className="truncate">{shared}</span>
              </span>
            )}
          </span>
        </Link>
        <AlbumMenu actions={actions} className={cn(CARD_MENU, 'top-2 right-2')} />
      </AlbumContextMenu>
      {actions.dialogs}
    </>
  )
}
