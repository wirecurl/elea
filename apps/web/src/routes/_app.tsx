import { useSuspenseQuery } from '@tanstack/react-query'
import { createFileRoute, Outlet, redirect, useMatches } from '@tanstack/react-router'

import { cn } from 'cn'
import { useMemo, useState } from 'react'

import { AppSidebar } from '@/components/app-sidebar'
import { HeaderSlotsContext } from '@/components/header-slots'
import { NoticesMenu } from '@/components/notices/notices-menu'
import { DrawnHandover } from '@/components/photo-edit/drawn-handover'
import { SearchField } from '@/components/search/search-field'
import { InvitationNotice } from '@/components/shared-library/invitation-notice'
import { ShortcutsProvider } from '@/components/shortcuts'
import { SidebarInset, SidebarProvider, SidebarTrigger } from '@/components/ui/sidebar'
import { AlbumUploads } from '@/components/upload/album-uploads'
import { UploadButton } from '@/components/upload/upload-button'
import { UploadPanel } from '@/components/upload/upload-panel'
import { UploadSync } from '@/components/upload/upload-sync'
import { UserMenu } from '@/components/user-menu'
import { useDocumentTitle } from '@/hooks/use-document-title'
import { useScopeFallback } from '@/hooks/use-scope-fallback'
import { isApiError } from '@/lib/api/client'
import { meQuery, navigationQuery } from '@/lib/api/endpoints'
import { useLiveUpdates } from '@/lib/live-updates'
import { m } from '@/paraglide/messages'

/** Everything behind sign-in. Without a session it sends the user to sign-in and back here after. */
export const Route = createFileRoute('/_app')({
  beforeLoad: async ({ context: { queryClient }, location }) => {
    try {
      const me = await queryClient.ensureQueryData(meQuery)
      // Before the sidebar is drawn, so that nothing hidden shows for a moment.
      await queryClient.ensureQueryData(navigationQuery).catch(() => undefined)
      return { me }
    } catch (error) {
      if (isApiError(error, 'unauthenticated')) {
        throw redirect({ to: '/sign-in', search: { redirect: location.href } })
      }
      throw error
    }
  },
  component: AppShell,
})

/** The sidebar component keeps its open state in this cookie; read back so a reload keeps it. */
function sidebarWasOpen(): boolean {
  return !document.cookie.split('; ').includes('sidebar_state=false')
}

function AppShell() {
  const { data: me } = useSuspenseQuery(meQuery)
  const title = useMatches({
    select: (matches) => matches.findLast((match) => match.staticData.title)?.staticData.title?.(),
  })
  const takesUploads = useMatches({ select: (matches) => matches.some((match) => match.staticData.uploads) })
  const titleHidden = useMatches({ select: (matches) => matches.some((match) => match.staticData.titleHidden) })
  useDocumentTitle(title)
  useLiveUpdates()
  useScopeFallback()
  const [header, setHeader] = useState<HTMLElement | null>(null)
  const [titleSlot, setTitleSlot] = useState<HTMLElement | null>(null)
  const [actionsSlot, setActionsSlot] = useState<HTMLElement | null>(null)
  const slots = useMemo(() => ({ header, title: titleSlot, actions: actionsSlot }), [header, titleSlot, actionsSlot])

  return (
    <ShortcutsProvider>
      <SidebarProvider defaultOpen={sidebarWasOpen()}>
        <a
          href="#main"
          className="sr-only rounded-full bg-primary px-4 py-2 text-sm font-medium text-primary-foreground focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50"
        >
          {m.skip_to_content()}
        </a>
        <UploadSync user={me.id} />
        <AlbumUploads />
        <DrawnHandover />
        <AppSidebar isAdmin={me.isAdmin} />
        <SidebarInset id="main" tabIndex={-1} className="outline-none">
          <header
            ref={setHeader}
            className="group/header sticky top-0 z-10 flex h-16 shrink-0 items-center gap-2 bg-frosted px-3 backdrop-blur-xl backdrop-saturate-150 md:px-6"
          >
            <SidebarTrigger className="md:hidden" />
            <div className="relative flex min-w-0 flex-1 items-center self-stretch">
              <h1
                tabIndex={-1}
                className={cn(
                  'truncate text-headline outline-none transition-opacity group-has-[[data-header-title]]/header:opacity-0',
                  titleHidden && 'sr-only',
                )}
              >
                {title}
              </h1>
              <div ref={setTitleSlot} className="absolute inset-0 flex items-center" />
            </div>
            <div ref={setActionsSlot} className="contents" />
            <SearchField />
            {takesUploads && <UploadButton />}
            <UploadPanel />
            <NoticesMenu />
            <UserMenu me={me} />
          </header>
          <div className="flex flex-1 flex-col px-4 pb-12 md:px-6">
            <InvitationNotice />
            <HeaderSlotsContext value={slots}>
              <Outlet />
            </HeaderSlotsContext>
          </div>
        </SidebarInset>
      </SidebarProvider>
    </ShortcutsProvider>
  )
}
