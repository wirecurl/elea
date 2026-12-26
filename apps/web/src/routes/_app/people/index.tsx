import { useQuery } from '@tanstack/react-query'
import { createFileRoute, Link } from '@tanstack/react-router'
import { cn } from 'cn'
import { EyeIcon, MaximizeIcon, SparklesIcon, UserRoundSearchIcon, UsersIcon, UserXIcon } from 'lucide-react'
import { type ReactNode, useState } from 'react'

import { CARD_MENU } from '@/components/cover-card'
import { EntryContextMenu, EntryMenu } from '@/components/entry-menus'
import { HeaderActions } from '@/components/header-actions'
import { IconButton } from '@/components/icon-button'
import { LeadingText } from '@/components/leading-text'
import { LibraryFilter } from '@/components/library-filter'
import { LoadError } from '@/components/load-error'
import { PagePlaceholder } from '@/components/page-placeholder'
import { Face } from '@/components/people/face'
import { usePersonActions } from '@/components/people/use-person-actions'
import { Button } from '@/components/ui/button'
import { Skeleton } from '@/components/ui/skeleton'
import { librariesQuery, meQuery, peopleQuery } from '@/lib/api/endpoints'
import type { PersonSummary } from '@/lib/api/schema.gen'
import type { EntryGroups } from '@/lib/entries'
import { formatCount } from '@/lib/format'
import { groupPeople, personName, photoCount } from '@/lib/people'
import { keepScope } from '@/lib/library-scope'
import { validatePhotosSearch } from '@/lib/timeline/views'
import { m } from '@/paraglide/messages'

export const Route = createFileRoute('/_app/people/')({
  staticData: { title: m.nav_people },
  validateSearch: validatePhotosSearch,
  search: { middlewares: [keepScope] },
  component: People,
})

const GRID = 'grid grid-cols-3 gap-x-3 gap-y-6 sm:grid-cols-[repeat(auto-fill,minmax(--spacing(36),1fr))] sm:gap-x-4'
/** Unnamed people come by the hundred; the page shows them in portions. */
const PORTION = 60

function People() {
  const scope = Route.useSearch({ select: (search) => search.scope ?? 'all' })
  const libraries = useQuery(librariesQuery)
  const people = useQuery(peopleQuery(scope))
  const me = useQuery(meQuery)
  const [showHidden, setShowHidden] = useState(false)
  const sharedLibrary = libraries.data?.find((library) => library.kind === 'shared')

  let content: ReactNode
  if (people.isError) {
    content = <LoadError error={people.error} onRetry={() => void people.refetch()} />
  } else if (people.isPending) {
    content = (
      <div role="status" aria-label={m.ui_loading()} className={GRID}>
        {[0, 1, 2, 3, 4, 5].map((index) => (
          <Skeleton key={index} className="aspect-square rounded-full" />
        ))}
      </div>
    )
  } else if (people.data.people.length === 0) {
    content = people.data.enabled ? (
      <PagePlaceholder
        icon={UserRoundSearchIcon}
        title={m.people_empty_title()}
        description={m.people_empty_description()}
      />
    ) : (
      <PagePlaceholder
        icon={UserXIcon}
        title={m.people_disabled_title()}
        description={m.people_disabled_description()}
        action={
          me.data?.isAdmin && (
            <Button variant="outline" nativeButton={false} render={<Link to="/admin/faces" />}>
              {m.people_open_settings()}
            </Button>
          )
        }
      />
    )
  } else {
    const { named, unnamed, hidden } = groupPeople(people.data.people)
    // Without one library chosen, those of the shared one are marked, as somebody may be in both.
    const markedLibrary = scope === 'all' ? sharedLibrary?.id : undefined
    content = (
      <>
        {named.length > 0 && <PeopleGrid title={m.people_named()} people={named} markedLibrary={markedLibrary} />}
        {unnamed.length > 0 && (
          <PeopleGrid
            title={m.people_unnamed()}
            description={m.people_unnamed_description()}
            people={unnamed}
            markedLibrary={markedLibrary}
          />
        )}
        {showHidden && hidden.length > 0 && (
          <PeopleGrid title={m.people_hidden()} people={hidden} markedLibrary={markedLibrary} />
        )}
        {named.length + unnamed.length === 0 && !showHidden && (
          <p className="text-sm text-muted-foreground">{m.people_all_hidden()}</p>
        )}
      </>
    )
  }

  const waiting = people.data?.suggestionCount ?? 0
  const anyHidden = people.data?.people.some((person) => person.hidden) ?? false
  return (
    <div className="flex flex-1 flex-col gap-8 pt-1">
      <HeaderActions>
        <LibraryFilter scope={scope} />
        {anyHidden && (
          <IconButton
            label={m.people_show_hidden()}
            aria-pressed={showHidden}
            className="aria-pressed:bg-muted"
            onClick={() => setShowHidden((shown) => !shown)}
          >
            <EyeIcon />
          </IconButton>
        )}
      </HeaderActions>
      {waiting > 0 && (
        <LeadingText icon={SparklesIcon} render={<Link to="/people/review" />}>
          {m.people_review({ count: waiting, shown: formatCount(waiting) })}
        </LeadingText>
      )}
      {content}
    </div>
  )
}

function PeopleGrid({
  title,
  description,
  people,
  markedLibrary,
}: {
  title: string
  description?: string
  people: readonly PersonSummary[]
  markedLibrary: string | undefined
}) {
  const [shown, setShown] = useState(PORTION)
  return (
    <section aria-label={title} className="flex flex-col gap-4">
      <div className="flex flex-col gap-1">
        <h2 className="text-headline">{title}</h2>
        {description !== undefined && <p className="text-sm text-pretty text-muted-foreground">{description}</p>}
      </div>
      <ul className={GRID}>
        {people.slice(0, shown).map((person) => (
          <PersonCard key={person.id} person={person} shared={person.libraryId === markedLibrary} />
        ))}
      </ul>
      {people.length > shown && (
        <Button variant="outline" className="self-center" onClick={() => setShown((count) => count + PORTION)}>
          {m.ui_show_more()}
        </Button>
      )}
    </section>
  )
}

function PersonCard({ person, shared }: { person: PersonSummary; shared: boolean }) {
  const actions = usePersonActions(person)
  const name = personName(person)
  const groups: EntryGroups = [
    [
      {
        key: 'open',
        label: m.menu_open(),
        icon: MaximizeIcon,
        link: { to: '/people/$personId', params: { personId: person.id } },
      },
    ],
    actions.entries,
  ]
  return (
    <>
      <EntryContextMenu groups={groups} render={<li className="group relative min-w-0" />}>
        <Link
          to="/people/$personId"
          params={{ personId: person.id }}
          className="flex flex-col items-center gap-2 rounded-2xl text-center outline-none focus-visible:ring-3 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background"
        >
          <Face id={person.coverFaceId} className="w-full" />
          <span className="flex w-full min-w-0 flex-col px-1">
            {person.name != null && (
              <span title={name} className="line-clamp-2 font-medium break-words">
                {name}
              </span>
            )}
            {person.name == null && <span className="sr-only">{name}</span>}
            <span className="flex items-center justify-center gap-1 text-sm text-muted-foreground">
              {shared && (
                <>
                  <UsersIcon aria-hidden className="size-3.5 shrink-0" />
                  <span className="sr-only">{m.scope_shared()}</span>
                </>
              )}
              <span className="truncate">{photoCount(person)}</span>
            </span>
          </span>
        </Link>
        <EntryMenu label={m.person_actions({ name })} groups={groups} className={cn(CARD_MENU, 'top-0 right-0')} />
      </EntryContextMenu>
      {actions.dialogs}
    </>
  )
}
