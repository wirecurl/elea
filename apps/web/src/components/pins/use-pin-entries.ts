import { useQuery } from '@tanstack/react-query'
import { PinIcon, PinOffIcon } from 'lucide-react'
import { toast } from 'sonner'

import { pinsQuery } from '@/lib/api/endpoints'
import type { Pin } from '@/lib/api/schema.gen'
import { useCommand } from '@/lib/commands/use-command'
import type { ActionEntry } from '@/lib/entries'
import { isPinned } from '@/lib/pins'
import { m } from '@/paraglide/messages'

/** To take a pin away, which is what `run` does. */
export const unpinEntry = (run: () => void): ActionEntry => ({
  key: 'unpin',
  label: m.pin_remove(),
  icon: PinOffIcon,
  run,
})

export const tellUnpinned = () => toast.success(m.pin_removed())

/** To pin something to the top of the collections or take it away, once it is known which; it goes into menus. */
export function usePinEntries(): (pin: Pin) => ActionEntry[] {
  const pins = useQuery(pinsQuery).data
  const command = useCommand()
  return (pin) => {
    if (!pins) return []
    return isPinned(pins, pin)
      ? [unpinEntry(() => command.mutate({ type: 'unpin', pin }, { onSuccess: tellUnpinned }))]
      : [
          {
            key: 'pin',
            label: m.pin_add(),
            icon: PinIcon,
            run: () => command.mutate({ type: 'pin', pin }, { onSuccess: () => toast.success(m.pin_added()) }),
          },
        ]
  }
}
