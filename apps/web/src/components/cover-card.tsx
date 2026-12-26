import { Link, type LinkProps } from '@tanstack/react-router'
import { cn } from 'cn'
import type { ReactNode } from 'react'

import { EntryContextMenu, EntryMenu } from '@/components/entry-menus'
import { entriesOf, type EntryGroups } from '@/lib/entries'
import { m } from '@/paraglide/messages'

/** The columns of a page of covers. */
export const COVER_GRID = 'grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 lg:grid-cols-4 2xl:grid-cols-6'

/** The menu button over a card, which is a `group`: always there where nothing hovers. */
export const CARD_MENU =
  'absolute rounded-full bg-background/70 backdrop-blur-md md:opacity-0 md:group-focus-within:opacity-100 md:group-hover:opacity-100 pointer-coarse:opacity-100 data-popup-open:opacity-100'

/** Photos that belong together, as one `picture` over their name in a list, with what can be done with them in a menu. */
export function CoverCard({
  link,
  picture,
  name,
  detail,
  groups,
}: {
  link: LinkProps
  picture: ReactNode
  name: string
  detail?: string
  groups: EntryGroups
}) {
  return (
    <EntryContextMenu groups={groups} render={<li className="group relative" />}>
      <Link
        {...link}
        className="flex flex-col gap-2 rounded-2xl outline-none focus-visible:ring-3 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
      >
        <span className="relative flex aspect-square items-center justify-center overflow-hidden rounded-2xl bg-muted text-muted-foreground">
          {picture}
        </span>
        <span className="flex min-w-0 flex-col px-1">
          <span className="truncate font-medium">{name}</span>
          {detail !== undefined && <span className="truncate text-sm text-muted-foreground">{detail}</span>}
        </span>
      </Link>
      {groups.some((group) => entriesOf(group).length > 0) && (
        <EntryMenu label={m.card_actions({ name })} groups={groups} className={cn(CARD_MENU, 'top-2 right-2')} />
      )}
    </EntryContextMenu>
  )
}
