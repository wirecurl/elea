# Concept

Elea grew out of a native desktop client for Immich. Its Rust core and Qt app move into this
repository and become clients of Elea's own server, next to a web app and mobile apps.

## Goal

A photo server for one household: a few people, their phones and decades of photos, with a shared
library that works the way iCloud Shared Photo Library does. It replaces Immich once it has proven
itself; until then Immich keeps running and stays the safety net.

The server is open source under AGPL-3.0. Anyone can run it, so it ships as a Docker image for amd64
and arm64 and runs well on a Raspberry Pi 5 or a NAS with 4 GB of memory.

Within scope: up to 10 users per server, 500,000 assets and a few terabytes, one machine.
Not a goal: hosting for many households, federation, a plugin system.

## Libraries

The data model starts from ownership, because everything else (sharing, sync, deletion) follows
from it.

- Every user has a **personal library**. A server has at most one **shared library**; its members
  are some or all of the users. Any user creates it while there is none and is its first member;
  members invite other users, who join only by accepting; any member renames it.
- An asset is in exactly one library at a time. Moving it changes that library, never copies it.
  The asset remembers its **contributor**, the user who brought it in.
- In the shared library every member may edit, favourite, caption, add to albums and delete.
  Favourites and captions of a shared asset are the same for every member.
- **Contributing:** per user a set of rules applied as assets arrive: everything, or everything
  taken from a start date, each optionally limited to camera photos. Without a rule nothing is
  shared automatically; manual moves work in both directions at any time. Rules by person in the
  photo may follow. Only members set rules, and a rule is checked once, when an asset
  arrives: it matches when it has no start date or the asset's local capture date is on or after
  it, and, if camera-only, the asset is a camera photo.
- **Camera photos** are those the device reports as taken with its camera (not a screenshot, saved
  image or download). Without a report from the device, an asset counts as a camera photo when its
  metadata names a camera.
- **Moving back:** only the contributor can move an asset from the shared library to their
  personal library. Deleting removes it for everyone; the contributor is told and is the only one
  who can delete it from the trash for good.
- **Notices** tell a contributor, while still a member, that others put their assets in the
  trash; their own deletions tell them nothing. What arrives while they have a notice not yet seen
  joins it, from any member at any time, so it reads "Ben and Cleo put 14 of your photos in the
  trash" and the badge counts notices, not photos. Once seen, the next deletion starts a new notice.
  Restoring takes an asset out of its notice and an empty notice goes; deleting for good keeps
  telling of it. Each user turns each kind of notice off or on, for every client; off marks the open
  ones seen and records nothing, and on does not catch up. Leaving drops the leaver's notices of the
  library and dissolving all of them. The bell also shows what needs attention, such as a full disk or a phone that
  stopped backing up (see **Alerts** below). Notices are account data (`/api/me/notices`), not synced;
  seen ones are forgotten after the trash period.
- A move of several assets happens for all of them or none; assets in the trash are not moved. An
  asset whose file the target library already holds is moved anyway and left to the duplicates
  review.
- **Leaving:** a member who leaves chooses to keep a copy of everything or only of what they
  contributed. Copies share the stored original; only the metadata is duplicated. The copies are
  the leaver's contributions, leave out what is in the trash and take over the leaver's own keys.
  The leaver's contribution rules end. When the last member leaves, every asset of the shared
  library moves into their personal library, and the library, its invitations and all rules go.
- **People** belong to a library. Those of the shared library are the same for every member, and each of them may
  name, merge and correct them, mark somebody in a photo whom the server did not find, and say that a find is no
  face; those of a personal library are its owner's alone. The server groups faces and may ask
  whether two are the same, but it never merges people and never changes what a user said. A photo that moves to the
  other library takes its faces along but not who they are: a name is written for the members of its library, and
  moving a photo is not agreeing to show them the owner's names. The server remembers it, unseen, for when the photo
  comes back. Dissolving the shared library moves its people with it, and a member who leaves with copies gets a copy
  of the people they show.
- Clients show both libraries together, as Apple Photos does. One of them alone is a filter behind an icon in the head
  of the photos, for the whole client and until it starts again. Other pages follow it and show the coloured icon only
  while it leaves something out. The search has filters of its own.
- **Trash:** deleted assets stay in their library's trash for 30 days, configurable per server.
  Any member puts an asset of the shared library in the trash or restores it; deleting it for good
  before its time is up is the contributor's, in a personal library the owner's. Clients show who
  trashed an asset and the days left.
- Albums belong to a user and can hold any asset the user can see. They show only what the user
  still sees and what is not in the trash; a leaver's albums follow the assets to the kept copies.
- **Shared albums:** the owner shares an album with single users of the server, each to look at it or to add to it as
  well, changes that and ends it; a member leaves whenever they like. A notice tells them of it. See
  [Shared albums](#shared-albums).
- **Smart albums** fill themselves by criteria, for example a person and a year. See [Smart albums](#smart-albums).
- **Album links** show an album to people without an account. Only the album's owner makes them,
  as many as they like, each with a label only the owner sees, an expiry unless turned off (30 days are
  suggested), an optional password, and downloads off unless allowed. The list marks links that expire
  within a week. A link shows the album's title and what the owner sees in it now,
  outside the trash and in its order: photos and videos with their capture time, nothing of place,
  camera, captions, people or file names. A downloaded original is the unchanged file, metadata
  included, which the owner is told. Of a photo edited in Elea a link gives only the edited picture, as what a
  crop took away may have been taken away on purpose; the link dialog says so. A link stops working when it
  expires, is revoked, its album is deleted or its owner disabled, and its visitors cannot tell these apart.
- **Guests add photos** through an album link whose owner allows it, once an admin has allowed it for the server. The
  owner looks at them first. See [Photos of guests](#photos-of-guests).

These rules follow Apple's Shared Library where its behaviour is documented. Where it is not, the
choice above is ours.

### Shared albums

A shared album is a second way to a photo, beside the library it is in. It leads to what is in the album, for as long
as it is in it and the user belongs to it, and to nothing else: search, timeline, places, people, memories, duplicates,
exports and sync know the libraries alone.

- **Whose photos:** whoever may add to an album adds what they see in their own libraries, so also what others brought
  into the shared one, as every member of that may use it. What somebody sees through an album alone they cannot add
  elsewhere: only who has a photo passes it on.
- **An entry stands on whoever added it.** It shows the others the photo while that user belongs to the album, their
  account is enabled and the photo is in a library of theirs. When it moves out of their sight, goes to the trash or
  their account is disabled, the album hides it, and shows it again when that is over. Nobody has to think of the
  albums a photo is in before moving it. Whoever has the photo in a library of their own sees it in the album in any
  case.
- **What a member sees** of a photo they do not have is what a link shows: the picture, the capture time and who added
  it. Not the place, as it often is somebody's home; not camera, caption, file name or favourite; and no people, whose
  names are written for the members of a library. Of an edited photo they get the edited picture alone, neither the
  history with who edited it nor the tables of its looks: what somebody tried and took back is theirs.
- **Downloads** of originals are off until the owner allows them, since an original carries its place. Switched on, it
  covers what the owner added and what others add from then on: somebody who added a photo while nobody could download
  it did not agree to more.
- **Changing:** a member changes nothing about photos that are not in their libraries: no caption, favourite, archive or
  trash, no turning, cropping, light or colour. They take out what they added, the owner takes out anything. Only the
  owner renames and deletes the album and makes links.
- **Leaving:** what a member added leaves the album with them, whether they go or are taken out, and the photos stay in
  their library. The owner's dialog says how many before it asks. Somebody who leaves the shared library keeps what they
  added from it as far as they keep copies.
- **A disabled owner** shares nothing: the album is out of the members' reach until the account is enabled.
- **The cover** is what the owner chose, or else the photo added last, of a smart album the one taken last. Each user sees
  the choice only while the album shows them that photo, and the server's own otherwise. It comes back with the photo,
  and a duplicate or a copy that takes its place takes over.
- **Links** to a shared album show only what the owner sees in their own libraries. A member agreed to the people in
  the album, not to everybody with a link; the link dialog says so.
- **Undo:** adding to an album and taking out of it can be undone for 30 days, once, by whoever did it. What others
  changed since stays.

### Smart albums

A smart album holds criteria instead of photos and shows what matches all of them now: library, people (all or at least
one of them), time (a year, dates, the last days or months), places, photos or videos, favourites, a collection,
cameras, who added it, other albums, and people and places to leave out. Smart search is no criterion, as it ranks and
does not decide. An album is smart from the start or never.

- **What it shows** is what its owner sees in the timeline: nothing from the trash or the archive, a stack once, a photo
  in both libraries once. New photos, corrected times and places and recognised people count at once. The last days
  and years go by the capture time as the camera showed it, today by the time zone of the server.
- **Adding and taking out by hand** is not possible; whoever wants that makes a normal album.
- **People** stay the same when they are renamed, hidden or merged, and count in the personal and the shared library
  when they have the same name in both.
- **What is gone** never makes an album show more. Where any of several people, places or albums is enough, the others
  still count; where all people are wanted or something is to be left out, the album is empty. The owner sees that a
  criterion no longer holds and can change it.
- **Sharing** hands out photos that nobody has looked at before, also those others add to the shared library. So the
  owner has to agree to that for each new member, each new link and each change of the criteria while others see the
  album. Members only look. They are not told the criteria, which name people and places.
- **An album that leaves something out is not shared.** A face nobody recognised or a photo without a place would show
  the others what was to stay back.

### Collections

Collections need no criteria from anybody: photos and videos that belong together by what is known about them. They have
a page of their own beside the albums, in three groups.

- **For you:** recently added, recently edited and taken by me. "Recently" is the last 30 days, and the photos go by
  when they arrived or were edited. Recently edited are the photos with an edit the user made themselves; going back
  to the original is none. Taken by me is what the user contributed and a camera took, neither from a guest nor taken
  over when leaving the shared library.
- **Media types:** videos, Live Photos, selfies, panoramas, bursts, screenshots and RAW. They go by what the files say.
  A photo sphere is a panorama, a stitched picture that says nothing of it is not.
- **Content:** documents, receipts, handwriting, illustrations and QR codes. They go by what a photo shows, which the
  server recognises by itself. See [What photos show](#what-photos-show).
- **What they hold** is what the timeline of the chosen library shows: nothing from the trash or the archive, a stack
  once, a photo in both libraries once. A collection without anything is not listed, nor is a group without any.
- **Pinned** stands at the top of the page: what somebody put there themselves, in their order. Favourites, the places,
  a collection, an album, a person and a place can be pinned, from their menu or page. Whoever pins nothing sees no
  difference, and what is pinned stays where it was as well. Pins are each user's own.
- **A pin says only what it is of.** Name and picture come from where the user sees that anyway. What they no longer see
  is not among the pins and is there again once they see it. An album that is deleted takes its pins with it, and a pin
  goes on with who takes over from a person: after a merge, or as their copy after leaving the shared library.
- **Search and smart albums** take a collection as a criterion. Taken by me and recently edited are then the owner's,
  also for those an album is shared with.

### What photos show

The server tells documents, receipts, handwriting and illustrations by how a photo looks and reads QR codes, so all of a
kind are in one place. It would rather miss a photo than put one where it does not belong.

- **Documents** are written pages and forms: letters, invoices, contracts, certificates. A receipt is found among the
  receipts and a screenshot among the screenshots, not here as well. **Handwriting** is a page or a board somebody wrote
  on, not a form with a few words filled in. **Illustrations** are drawn, painted or made on a computer. Identity cards
  are no kind of their own.
- **Correcting:** "Not a receipt" takes photos out of the collection they show in, and "Recognised as…" says for one
  photo what it is. Whoever may change the photo can do both, for everyone who sees its library. What somebody chose
  stands above what the server finds, today and with any later rule. QR codes are read, not judged, so there is nothing
  to correct.
- **How far it is:** a collection says while photos are still to be looked at, and never that it is empty before that.
  When smart search is off or its model missing, or `elea-ml` cannot run, the page says so. What was found stays.
- **A QR code** is marked on the photo when asked for, with the text in it. A click shows what the code says. An address
  of a page is shown with its host set off, and only a second click opens it. Letters of other alphabets in the host are
  pointed out, and characters that hide or turn others are spelled out. Anything else can only be copied. The server
  never follows a code.
- **Who sees it:** members of the library. Links, shared albums and guests are told neither what a photo was recognised
  as nor what its codes say, but as pixels they are in the photo.
- **The apps** have all of it, see [Collections on Android](#collections-on-android) and [on the
  desktop](desktop.md#collections).

### Photos of guests

At a wedding or on a school trip somebody without an account opens a link, says their name and sends photos and videos.

- **One right per link:** look at the album, look and add, or only add. A link that only adds is a letterbox: it names
  the album and shows nothing of it. Only links to albums filled by hand can take photos, and a new link only shows.
- **An admin turns it on** for the whole server, as the server then opens files of strangers. While it is off, links
  keep their right and only show.
- **Nobody but the owner sees what was sent** until the owner takes it in: it is no asset yet, so the album, the
  timeline, members, links, search, people, memories, sync and export do not know it.
- **Taking in** makes it a photo of the owner in their personal library and an entry of the album. The name the guest
  gave stays with it as information. It is always shown as that of a guest, since anybody can give any name. If the
  album is gone, the photo goes to the library alone. What the owner has already is marked, and taking it in again adds
  no second one.
- **Refusing** can be undone for 7 days, then the file is deleted. It can be deleted for good at once, after a question.
- **Undecided files are deleted 60 days** after the last one of their batch arrived. The owner is told 7 days before,
  and nothing is deleted sooner than 7 days after that. The guest reads that the photos wait for the owner.
- **When the link ends**, by its date, by being revoked or with its album, an upload under way stops. What arrived whole
  still waits for the owner. Nothing arrives while the owner is disabled.
- **Guests are told nothing** about the library: a photo the owner has is answered like any other, and nobody learns
  what became of theirs. They cannot take back what arrived.
- **Place and time** stay in the files, which the page says before anything is sent. Leaving out the place would mean
  to change the file, and to do so reliably for every format, in maker notes and in videos, is more than can be
  promised.
- **A notice** tells the owner once per link and burst of files, not once per photo.

## Assets and resources

- An **asset** is what the user sees as one item. Its **resources** are the files behind it: the
  original photo or video, the paired video of a Live Photo, an edited rendition, the RAW of a
  RAW+JPEG pair. This matches `PHAssetResource` on iOS and the probe's `asset#resource` keys.
- Originals are never modified. Edits made on a device arrive as an additional resource; those made in
  Elea are settings kept with the asset (see [Editing](#editing)).
- Every resource is identified by its SHA-256, computed while it streams in. The same bytes are
  stored once, however many assets or libraries refer to them.
- **Capture time** is stored as local wall-clock time plus the UTC offset when the file has one.
  Without an offset, the time zone is looked up from the GPS position; without a position the
  time stays local and is marked as such. Without any time in the file, the device's creation time
  of the file stands in, in UTC, marked as coming from the client. The desktop store already sorts
  by local time.
- **Corrections:** the capture time and the location of one or many assets can be corrected: one time for all, a
  shift that keeps the distances, another UTC offset with the same wall clock, another position or none. The value is
  kept with the asset, wins over the files, stays when they are read again and is never written to them; what the files
  say is shown beside it and comes back with a reset. A shift keeps each offset, and correcting the location moves
  neither the clock nor the offset. A correction belongs to the asset, so a Live Photo or a RAW pair moves as one and a
  burst stays stacked; a copy in another library keeps its own. It moves nothing between libraries: contribution rules
  decide only when an asset arrives. In the shared library any member corrects, for all.
- **Roles** of resources follow `PHAssetResourceType`: `photo`, `video`, `audio`,
  `alternatePhoto` (the RAW of a pair), `fullSizePhoto` and `fullSizeVideo` (edits),
  `pairedVideo` and `fullSizePairedVideo` (Live Photo), `adjustmentData`, the three
  `adjustmentBase…` roles and `photoProxy`, plus `sidecar` for metadata files. Cameras, the desktop
  and Immich send `photo` or `video`; a file in any other role needs a key to find its asset.
- The **primary resource** is the asset's photo, else its video; a processed photo comes before a
  RAW, else the earliest. An asset is visible once its primary resource is there.
- An asset **shows** its RAW when the user chose so, else its newest edit, else its newest
  processed original, else its primary resource. Thumbnails and previews are made from that file, and an
  edit made in Elea applies to it.
- Metadata read from the files (EXIF, QuickTime, XMP) is kept raw next to the parsed fields, so a
  better parser later can rerun without the originals leaving the disk.
- A photo **with motion** is one with a paired video, or one whose shown file holds a video itself. Android
  cameras write such motion photos: an MP4 behind the JPEG or in a box of the HEIC, found through the XMP
  (Motion Photo, the older MicroVideo) or Samsung's trailer. The API calls both a Live Photo. An edit that lost
  the video has no motion, nor has the RAW of a pair.

### Pairs and stacks

One exposure is shown once, however many files it came as. This is matched on the server, so it
holds for every way in: phone, folder import on the desktop, the imports from Immich, a Takeout or a folder.

- **Pairs** are files of the same exposure: RAW and JPEG or HEIC from a camera, a photo and its
  Live Photo video, an original and its edited rendition. They become one asset with several
  resources. iOS already delivers them grouped; everything else is matched on arrival.
- Camera files are paired by camera body (serial number or model), capture time including
  subseconds and, where present, image number or unique id, never by filename alone: the JPEG may
  arrive from the phone over the camera's Wi-Fi and the RAW days later from the desktop. A RAW
  pairs with a processed file of the same make and model taken at the same second and subsecond,
  among the uploader's own assets they still see, when the subseconds are not zero or image
  number or unique id agree, and no serial, image number or unique id differs. It takes exactly
  one such asset still missing that half; otherwise the file becomes an asset of its own. A Live
  Photo's photo and video pair by their content identifier the same way.
- A pair shows the processed image (JPEG or HEIC) by default, with a RAW badge. The user can switch
  the asset to show the RAW and export either file.
- The size and duration of an asset are those of the file it shows: of what a phone or another
  program made of the original, once that is there, and of the RAW while that is chosen.
- **Stacks** are separate exposures that belong together: bursts and exposure brackets. Each stays
  its own asset; the stack is shown as one with its key photo and opens to the rest. Bursts are
  stacked automatically from the burst id the camera writes, per library. The key photo is the
  earliest, since the metadata read does not tell which one the camera picked, until someone who
  sees the library picks another; it stays the key while it is in the stack. A stack is not taken
  apart by hand: it follows the burst id, so the next file of the burst would stack it again.
- A RAW and a JPEG that are two assets in Immich become one asset on import, by the same matching.

### Duplicates

Duplicates are handled in three levels, each with its own certainty. Nothing is merged or deleted
without the user unless no information can be lost.

1. **Identical files** (same SHA-256 and size) are certain. The bytes are stored once. The same user
   uploading them again gets the existing asset back instead of a new one. When two members
   contribute the same file, the shared library keeps one asset with the first contributor.
2. **The same asset seen again:** an asset is also known by its keys: `(device, local id)`, the
   iCloud identifier that stays the same across a person's Apple devices, and the Immich id. A known
   key with new bytes (an edit, a newer rendition) adds a resource to the existing asset. A phone
   skips an upload only on proof, a known key or a known hash, never because something looks
   similar. A key of an asset the uploader cannot see is ignored, so it never reveals another
   user's asset, and a client is shown only its user's own keys.
3. **The same photo in a different file** (recompressed by a messenger, exported with changed
   metadata, HEIC and its compatible JPEG, a Google Takeout copy) is found by a perceptual hash of
   the pixels together with capture time, aspect ratio and colour; videos by duration and the hash
   of their poster frame. Such matches are only suggested, in a review list.
   - Pairs, members of one stack or burst, shots the camera numbered apart, edits of one asset and
     assets a user already merged or dismissed together are never suggested.
   - Merging keeps the best original, whatever was cut from it since: the shared library's over a
     personal copy, then most pixels, then the original format (RAW, HEIC, AVIF, PNG, TIFF, MOV)
     over JPEG or MP4 over the rest, then more metadata, the larger file, the earlier arrival. The
     user may pick another. The kept asset takes over what the others add: favourite if any was,
     every album entry whose owner sees it, a location and a caption or capture time it lacks, and a
     corrected location where its own is only the file's. Differing captions or capture times must
     be picked in the review; the server refuses the merge otherwise.
   - The other assets go to the trash. Restoring them undoes the trashing, not the takeover: the
     kept asset keeps the caption, time, location and album entries it took over.
   - A merge names the assets the user reviewed and is refused when the group shows others by then.
   - The review compares two assets of a group on the whole screen, side by side or in one place to
     flip between, zoomed and panned together at the same spot. It loads the original once the
     screen shows more pixels than the preview and the browser decodes the format. Their fields line
     up below, the place by name with its coordinates: those that differ stand out, the one the keep
     rule decided by marks the value it prefers. The fields share the height with the photos through
     a splitter and can be hidden; the split is kept. All of it comes from what the server already
     stored (metadata, resources, albums the viewer sees); nothing is read from the files for it.
     Keys choose, merge, dismiss and step to the next group, past the loaded page into the next. The
     list and the review share what was chosen for a group.
   - Suggestions compare assets within one library only, so one user's personal library is never
     compared with another's, and within the shared library every member sees them and may merge or
     dismiss them.
   - Search embeddings (stage 4) add candidates such as crops; they go through the same review.

In the combined view, a personal asset whose file is also in the shared library is shown once, and
the user is offered to remove the personal copy: a suggestion of its own, which only the owner sees
and which always keeps the shared asset. The matching is tested against a generated corpus, false
positives first: bursts, brackets, near-identical shots and edits must never be suggested.

## Storage

- **Originals** are content-addressed: `originals/<2 hex>/<2 hex>/<sha256>`. A file is written to a
  temporary name, hashed, `fsync`ed and renamed into place; nothing ever overwrites one. No path is
  derived from client input, so filenames are metadata only.
- **Derived files** (thumbnails, previews, transcoded video) live in a separate directory that can
  be deleted and rebuilt at any time and is left out of backups.
- **Database:** SQLite in WAL mode. One process, one household and a single writer make a database
  server unnecessary, a backup is one consistent file, and the desktop store already uses it.
  Vector search for faces and smart search fits as well: a brute-force scan of 500,000 embeddings takes well
  under a second.
- **Integrity:** a scrub job rehashes originals in the background and reports any mismatch or
  missing file. The Integrity page of administration lists what it found, with each checksum, or says that all
  is well.
- **Export:** a readable copy of a library in folders by year and month, with original filenames,
  edited photos also as they are shown, and a metadata sidecar per asset, so the photos stay
  reachable without the server. The command line writes it to a directory; every user downloads it
  in parts of a chosen size on the account page, for the personal library and as a member for the
  shared one.
- **Download:** a selection of up to 1,000 assets and 32 GiB as one ZIP archive of the originals
  they show, streamed while it is written.

## Backups

- Every night the server writes a snapshot of the database with SQLite's online backup into the
  originals volume and keeps the last 14. Snapshots are on by default; the admin turns them off and
  on in the settings, which also list the snapshots and make one on request. A file backup of that
  one volume therefore holds originals and a matching database.
- Originals are never changed or renamed, so restic, Borg or rsync only ever transfer new files. The
  documentation ships a tested procedure for them; the server does not copy files elsewhere itself.
- An admin goes back to a snapshot on the Backups page while the server runs, after seeing what would change. A
  snapshot of the present comes first, photos that arrived since stay, and no original is deleted.
- A fresh server offers whoever holds the first admin's invitation to restore from a snapshot in its data directory.
  Before it changes anything, it checks that every resource the snapshot knows exists with the right hash and says how
  many are missing.
- The Backups page says when the last snapshot was, whether the originals were read and intact, and that copies on the
  same disk are no backup.
- Restoring a backup into an empty server is part of the test suite.

## Uploads

- **Protocol:** IETF Resumable Uploads for HTTP. `URLSession` speaks it natively, which the PhotoKit
  extension uses, so a 1 GB video resumes instead of starting over. Clients without it send a plain
  request; both paths end in the same import. [Uploads](uploads.md) describes the protocol for
  client authors.
- A resource is uploaded with its device, its local asset id and its resource type. Resources of
  one asset arrive independently and are grouped by `(device, local id)`; the asset appears once
  its primary resource has arrived.
- A client asks which of its `(local id, resource)` keys the server already has before it uploads.
  A file whose hash the server already stores is linked instead of kept twice.
- On import the server applies the uploader's contribution rules, extracts metadata and queues
  thumbnails. The asset is visible to the uploader as soon as it is stored, with a placeholder
  until its thumbnail exists.
- Every way in ends in the same import, which finds a file's asset in this order: by key, by
  identical bytes in an asset the uploader sees, by pairing, else it makes a new asset in the
  library the uploader's rules choose.

## Sync

Clients keep a full local store and read only from it; the server is the source of truth.

- Every row that a client mirrors carries the sequence number of its last change, from one counter
  for the whole server. For a user, a row counts as changed at that number, or at the user's
  joining of its library when that came later, so joining sends what the library held.
- `GET /api/sync?after=<cursor>` returns, in pages, the users by name, the user's libraries with
  their members, stacks, assets with their resources, the user's albums and album entries, and
  tombstones, with a new cursor and whether more follow. A first sync is the same request without a
  cursor. Rows are ordered by sequence number, then kind (tombstones first), then id, and the
  cursor names the last row sent, so the rows of one change split cleanly across pages and writes
  between pages arrive later.
- Anything that disappears for a user leaves a **tombstone**: a library the user left, an asset
  deleted or moved where the user does not see it, a dissolved stack, a deleted album, an asset
  taken out of an album. A client applies a page's tombstones before its rows; a library tombstone
  removes what the client holds in that library, an asset tombstone the asset's album entries.
  Tombstones are kept for 90 days; a cursor that needs pruned ones, or is ahead of the server, gets
  `410 resync_required` and the client syncs from the start.
- The server packs a page with gzip for a client that asks for it, which makes it a seventh of the size: 50,000 photos
  are 10 MB instead of 70. A page holds no tokens or other secrets that its size could give away beside what somebody
  else wrote (BREACH).
- A server may be newer than its clients: they skip fields and kinds of tombstones they do not know.
- Changes from clients are **commands** (`POST /api/commands`) under a client-generated UUIDv7: favourite, archive,
  caption, which file of a RAW pair to show, the key photo of a stack, trash, restore, delete for good, correct, reset
  and undo a correction of capture times and locations, set, turn, adjust, reset and undo the edit of photos, create,
  rename, delete, fill and empty an album, and undo filling and emptying it. A command over several assets applies to
  all or none. Applied commands are kept for 30 days: the same id with the same content answers with the first result,
  with other content `409 command_conflict`. A refused command changed nothing and may be sent again. This fits the
  persistent change queue the desktop client already has.
- **Conflicts:** fields are last-writer-wins in the order commands arrive. A delete wins over an
  edit: an asset in the trash refuses edits with `409 asset_trashed` until it is restored, while
  taking it out of an album, restoring and deleting it for good still work.
- **Shared albums** are not mirrored. Sync delivers a user's own albums with the entries whose assets are in their
  libraries, so an app that does not know shared albums shows its user no album of somebody else and none of the
  photos others added to theirs. To offer them, an app reads `GET /api/albums` and `GET /api/albums/{id}/assets`
  online, as the web app, the [Android app](#shared-and-smart-albums-on-android) and the
  [desktop app](desktop.md#shared-and-smart-albums) do: each album says whose it is and what the user may do, each entry
  whether its asset is in the user's libraries. Pictures of the others come from below `/api/albums/{id}/assets`. To
  show them offline without having read them, sync needs kinds of rows and tombstones of its own for them.
- **Smart albums** are not mirrored either, so an app that does not know them shows none and breaks nothing. To offer
  them, an app reads them online like shared albums; `smart` marks them and `criteriaGone` says that a criterion no
  longer holds. `GET /api/albums/{id}/criteria` answers the owner with the rule as it stands and what in it is gone,
  `POST /api/albums/preview` with what a rule would show, `GET /api/cameras` with the cameras to choose from; the
  commands are `createSmartAlbum` and `setAlbumRule`. A rule carries its version, so an app offers to edit only what it
  knows: 1, or 2 where it names a collection.
- **Collections** can be told from the local store: an asset says whether its contributor took it, which kinds of photo
  it is (`traits`) and when the user last edited it. An app that synced before these fields existed has them only for
  what changed since, so it syncs anew before it shows collections. A server that answers `GET /api/collections` with
  404 does not tell them. `collection-cases.json` in `crates/protocol` holds examples of what belongs to each, which the
  server and every client that tells collections itself are tested against.
- **Pins** are not synced: `GET /api/pins` tells them in their order, and a change moves the highest sequence number of
  the user, so an app asks again after each sync. A server without it answers 404. An app leaves out a kind it does not
  know. The commands are `pin`, `unpin` and `movePin`, each for one pin, so changes made offline on two devices both
  count. To move or take away what is gone, or put something before it, is no error.
- **What photos show** is part of `traits` too. A server that recognises it answers `GET /api/collections/progress`, one
  without it 404. A photo recognised or corrected changes like any other, so the sync brings it. `setContent` corrects,
  and `GET /api/assets/{id}/codes` tells the QR codes of a photo with the trait `qrCode`. An app never opens what a code
  says by itself. What counts as the address of a page, its host and hidden characters are told by `crates/code-text` for
  the apps and by the web app itself, both tested against the same `cases.json`.
- A server-sent event stream (`GET /api/events`) sends the highest sequence number at which something the user sees
  changed, on connecting and whenever it moves; clients then pull. That includes invitations into the shared library, to
  the invitee and the members, suggested duplicates, to those who see them, shared albums, to their owner and members,
  and a user's contribution rules, album links and notices, to that user: they are not mirrored, so clients fetch them
  again. Changes the user cannot see send nothing, so no one learns when others are active. A user has at most 8 streams
  open. A stream ends when its session or device is signed out or its user disabled, else after 15 minutes, and the
  client reconnects.

## Media processing

- Thumbnails and previews with libvips (HEIC, AVIF, RAW through libheif and libraw), video posters
  and transcodes with ffmpeg, a thumbhash per asset. Sizes and formats are picked by what the
  clients decode fastest, not fixed here.
- Video plays from its **light version**, which starts at once everywhere: phones record at 50 Mbit/s and more, with the
  index behind the media data, faster than many a Wi-Fi brings it. The server makes it ahead for every video that is not
  light itself. The original stays a choice while a video plays, and downloads, shares and exports always give it.
- Work runs from a persistent job table, so a restart resumes where it stopped. Uploads and
  thumbnails for what a user just added come first, then the light versions of new videos, then the backlog, and the
  light versions of the videos that were there before last.

## Editing

Photos can be turned by quarters, mirrored, straightened, freed of leaning lines and cropped, freely or to a ratio.
Their light and colour can be changed by hand, with built-in looks and with presets, those of Lightroom included.

- **An edit is settings** kept with the asset, never a changed or an additional original, and mirrored like its other
  fields. `PhotoEdit` in `crates/protocol` defines what the numbers mean, down to the rounding, and `edit-cases.json`
  beside it holds examples that every client's drawing is tested against. Later settings are further fields; a client
  that finds one it does not know shows the server's picture.
- An edit always starts from the file, so quality is lost once however often it changes, and removing it brings back
  exactly what was there. In the shared library any member edits, for all; the last one wins.
- **The server draws it** in the media processes: thumbnail, preview and a JPEG in full size (quality 92 without colour
  subsampling, with the colour profile of the file and no other metadata). Edits come before all other jobs, and one
  starts even while as many run as may, unless the memory takes no more. Until an edit is drawn, and when that fails,
  the photo shows as before, which is the edit drawn last if there is one, and clients say so. Saving the edit again
  tries again.
- **The asset shows the edited picture everywhere:** its width, height and thumbhash are those of the edited picture,
  and the thumbhash is new with every drawing, so nothing stays in a cache. In the sync the picture also stands among
  the resources in the place of the file it is made from, so that apps that know nothing of edits show and save it. A
  thumbnail or preview with `?unedited=true` is that of the file.
- **What goes by the photo as taken:** faces and their boxes and recognised text, which only move along for display,
  search vectors, the finder of duplicates and everything about originals, such as the check before a phone frees space. No crop loses a
  face or has one detected anew; one cut away altogether has an empty box at the rim. When duplicates are merged, the
  kept photo takes over an edit if it has none and is of the same shape.
- An edited Live Photo is a still: its video would show what the crop took away. Without the edit it plays again. Videos
  cannot be edited.
- **Copies and files:** an edit and its history go along when an asset moves or is copied into another library. A ZIP
  holds the edited picture as `NAME-edited.jpg`. An export holds the original and the edited picture, with the settings
  and the history in the sidecar and the tables of imported looks. Snapshots hold all of it, and a restored server
  draws the pictures again. The Immich import takes originals only.
- **An edit of a later version** the web app does not take for one of its own: it asks to load the page again.
- **The web app** edits from the viewer and the context menu (E), in the parts Crop, Looks, Light, Colour, Detail and
  Masks, and turns a selection without the editor (R and Shift+R). Over a selection it also lays a look or preset, and
  the light and colour copied from one photo (C and V). It draws the edit itself while it is made; the server's picture
  is the reference. What it has drawn goes on showing after saving, in the viewer and on the tiles, until the server's
  picture has loaded. The same holds for turning, for the way back to the original and for undo; over a selection it
  draws the tiles on screen.
- **A closer look in the web editor** is there in every part but the crop: Ctrl and the wheel or two fingers zoom at the
  pointer, a double click goes to where each pixel of the photo is one of the screen, and back. The wheel, a drag beside
  the tools and any drag while the space bar is held move the photo. Beyond the size of the preview the editor reads the
  visible part of the file itself. That part is developed like the photo: maps, masks, vignette and grain go by its place
  in the whole.
- **The original is a key away:** O, or the badge of an edited photo, switches the viewer to the original and back, and
  shows it for as long as it is held, at the same spot as large as before. The editor has the same key. The original is
  the untouched photo where one arrived with an edit of a phone, otherwise the file the photo shows without the edit
  made here: of a RAW pair the one that is chosen, of a Live Photo the still. The untouched photo comes as a preview the
  server makes the first time somebody looks at the photo, so HEIC shows in every browser. Guests of a link have no such
  key.
- **Side by side:** Shift+O or the menu shows the original beside the edited photo on the whole screen, or above it
  where that shows both larger, as on a phone. They are zoomed and panned together: first each shows whole, and from
  twice that size on both show the same part at the same size, however the edit crops, turns or straightens it. With
  a perspective that holds for the middle of the photo. The edit
  of a phone does not say what it cut away, so there it is the same spot of both.
- **The desktop app** turns, crops, straightens, mirrors, corrects the [perspective](#perspective) and changes light and
  colour like the web app, with looks, presets and copies, over a selection and offline too, shows the history and has
  the same key for the original; see [Editing](desktop.md#editing). Presets are imported and sorted in the web app.
- **The Android app** crops, straightens, turns and mirrors with touch, changes light and colour like the web app and
  lays on looks and presets, over a selection as well, copies and pastes light and colour, all of it offline too, and
  shows the history; see [Editing on Android](#editing-on-android).

### Perspective

- **Two numbers** from -100 to 100, vertical and horizontal, show a photo as if the camera had not been tilted, 100 for
  30 degrees. So the lines of a building stand upright that was taken from below. The files of many photos do not say
  how wide their lens was, so every photo counts as taken with about 26 mm, the main camera of a phone: leaning lines
  get straight with any lens, only the proportions of a building are a little off for others.
- It comes first of all, in the photo as its file is displayed, before it is mirrored, turned, straightened and cropped.
  The sliders act on the photo as it is seen, whichever way it is turned. `perspective-cases.json` holds examples.
- **The crop** never shows anything beside the photo. It is as large as it can be in its shape, and grows back when the
  perspective goes. Each client fits it itself while a finger moves; `crop-cases.json` holds examples all of them are
  tested against, so the same sliders give the same crop everywhere.
- **The server draws it itself,** as its picture library has nothing for this that is sharp and needs little memory: in
  tiles, from the photo the confined process has decoded, each pixel with a filter that covers more of the photo where
  that gets smaller. Colour profile and bit depth stay. Photos without a perspective go the way they always went.
- **Faces and words** move along: the middle of a frame goes where the photo shows it, and its sides grow as the photo
  does there. The frame of a large face at the edge of a strong perspective fits less closely.
- **An app that does not know it** cannot take it away by accident: the server refuses an edit that does not mention the
  perspective a photo has, and the app says that the photo looks different by now. Setting everything back is no
  accident and works from every app. One that knows it always mentions it, as an empty one where there is none, but
  not to a server too old to know it, which would refuse the edit.
- Finding the leaning lines by itself may come later.

### Light and colour

- **Settings:** exposure, contrast, highlights, shadows, whites, blacks, even light, temperature, tint, vibrance,
  saturation, a curve for all channels and one for each, hue, saturation and luminance of eight colour ranges, grading
  of shadows, midtones, highlights and everything, a look with a strength, texture, clarity, dehazing, a vignette with
  its midpoint, feather and roundness, and grain with its size and roughness. What is neutral is left out, so an edit
  made before these existed means what it did.
- **One definition:** all but even light, the last five and [masks](#masks) say what happens to a pixel by its colour
  alone. `crates/color` defines that function and samples it into one table, 65 steps a side with a curve in front that
  puts the steps where the function bends. The server, and every client on its graphics card, only look pixels up in
  such a table, so they need no colour mathematics while they draw, and a look costs no more than a slider.
- **Colour space:** the numbers are linear light with the primaries of ProPhoto RGB and the white of D65, wide enough
  for Display P3. Exposure and white balance multiply light, and what rises above white is rolled off. Tone bends one
  curve that keeps hues; ranges, vibrance, saturation and grading work in Oklab, where grey stays grey. The result is
  brought back into the space of the photo, a wide one stays wide.
- **Even light** brightens dark areas and darkens bright ones, which goes by the place of a pixel and comes before the
  table. A map of at most 256 cells a side tells how bright the area around each place is, sharp at edges, so no light
  bleeds around a person. A dark area without any differences in it, such as an outline against the sky or a night,
  stays dark. The map is of the whole photo, so a crop changes nothing in it, and the light is the same in every size.
  It is off unless someone moves its slider: no style and no correction chooses it. `even-cases.json` holds a picture
  and what becomes of it.
- **Texture, clarity and dehazing** come before the table too, and go by a second map of the whole photo with at most
  512 cells a side, beside one of fine differences with at most 2048. Clarity strengthens or softens how far a pixel
  is from the area around it, texture the fine differences alone. Neither draws a halo at a hard edge, as the areas end
  there. Dehazing takes away as much of the colour of the haze as lies over each place, never all of a channel, so that
  shadows do not drown, and leaves what is as bright as the haze, so that the sky keeps its gradient. A photo without
  haze hardly changes. Below 0 it adds haze everywhere alike.
- **Skin** gets half of what texture and clarity add and all of what they take. It is told by its hue, not by how light
  it is, and where the shade leaves no hue by the skin around it. Tests ask for the same in all ten tones of the Monk
  scale, in warm and in cool light too.
- **The vignette** comes after that, on what the crop leaves, however the photo is turned. `detail-cases.json` holds
  what becomes of a picture by these four. No correction chooses them, and a preset brings them only if it has them.
- **Grain** comes last of all and lies on what the crop leaves, too. Its size is a part of that picture, so every copy
  of it has the same grain and a thumbnail shows less, as if the photo had been made smaller. It is a fixed pattern of
  random numbers under smooth bumps, one in each of 900 to 3600 cells along the longer side: the same whenever it is
  drawn, without an edge, a tile or a direction. All channels move alike, so it has no colour. It is strongest in the
  middle tones and gone in black and white. Roughness mixes in clumps 2.6 times as large. `grain-cases.json` holds
  examples. With much of it a JPEG takes up to three times the space.
- **A server says** in `GET /api/server` which settings it draws (`editing`), for the apps, which may be newer
  than it. They hide what it does not draw, but keep it in a photo that has it. Until the server's picture is there they
  draw all of it themselves, a bright vignette over colours beyond sRGB a little differently: they only have the
  preview.
- **Dragging stays smooth**, as the pattern of the grain is found once for a size and a roughness, in the background,
  and only its strength changes with the slider. No editor shows grain while cropping: it lies on the crop, which
  changes meanwhile.
- **How exact the table is:** 99 % of all colours are less than 0.2 hundredths of the Oklab scale from the function
  itself. Only strong brightening of dark photos reaches 1.1, up to one of 255 steps in greys. Gradients as in skies
  show no steps that the photo does not have.
- **The web app has the function in TypeScript.** The crate as WebAssembly would need another toolchain in development,
  CI and the image and a download before the first slider moves. What keeps them together is `crates/color/cases.json`:
  settings and colours with what comes out, which the port is tested against to a millionth.
- **The desktop and the Android app have the crate itself.** `crates/editing`, on top of it, is all of an editor but its
  controls, the store and the network. The Android app reaches it through `crates/android`, which is built for 64-bit
  processors only, so Android refuses the app on others.
- The web app works on the preview, at most 2048 px and in sRGB, so a photo costs the same whatever its size. A Display
  P3 photo shows its colours outside sRGB only in the server's picture. Without WebGL2 the processor draws, more
  slowly.
- **Looks:** fifteen, eleven in colour and four in black and white. They are settings as anyone could make them, with
  names of their own in both languages.

### Masks

- **A mask gives a part of a photo light and colour of its own:** exposure, contrast, highlights, shadows, whites,
  blacks, temperature, tint, saturation, texture, clarity and dehazing, on top of those of the photo. It is a gradient, a
  circle or strokes of a brush, may be inverted, and a brightness range can narrow it. A photo has at most eight.
- **It lies in the photo as its file is displayed,** in parts of the longer side, so it stays on what it was made for
  whatever is cropped, turned or straightened later.
- **Its sliders are those of the photo.** A mask over all of a photo does the same as moving the sliders of the photo as
  far, with its look, and no two add up beyond the end of a slider. Where masks meet, what each changes adds up, so
  their order does not matter. Each has a colour table of its own; what depends on the place is worked out once, with
  the amounts of the photo and all masks there.
- **The brightness range** goes by the file, not by what the edit makes of it, so no slider moves it. It asks how bright
  the brightest thing right around a pixel is: judged by itself, each twig in front of the sky would be left out. A
  guided filter carries that to the edges of the photo itself in every size, so nothing shines around a roof, also at
  200 megapixels. `mask-cases.json` in `crates/color` holds examples of all of this.
- **Copying light and colour**, a look, a correction and a preset leave the masks of a photo alone, and what is copied
  has none. Only setting everything back takes them away. As with the perspective the server refuses an edit that does
  not mention the masks a photo has.
- **Limits:** 100 strokes in a mask and 3000 points in all strokes of a photo, which is about 35 KB. The history keeps of
  each step only the masks and strokes that changed.
- **The web app** adds a gradient or a circle in the middle of what the crop leaves. Handles, lines and the arrow keys
  move the shape over the photo, and a small picture in the list shows where each mask is. An eye lays its area over the
  photo in red, which also shows while the shape or the brightness range changes and goes as soon as a slider changes
  light or colour, as nobody could judge that under it.
- **The brush** in the web app begins a mask with its first stroke, or paints and erases on a gradient or circle. It has
  a size on the screen, so a closer look makes it finer. While a stroke is drawn only the cells around it are worked out
  and shown in red; light and colour follow when it ends. It keeps no more points than tell where it went, to 3 % of its
  radius, and is dropped when it was only the first of two fingers. Undo takes it back.
- **While a slider moves** the web app draws masks with tables of 17 steps a side, else of 33, and works out only what
  changed: the area of a mask that moves, the table of one whose slider does. Without WebGL the processor draws the
  same, smaller.
- **The Android app** has them as an own part of the editor, described [there](#editing-on-android), if the server is new
  enough to draw them.
- **The desktop** does not know masks yet: it shows the picture of the server, says in the history that a newer version
  made a step, turns and sets back such a photo, and does not open it in the editor.

### Styles fitted to the photo

A look or preset is made for a well exposed photo of usual colours. On any other it would drown shadows, blow out
lights or colour skin. So a style, which is either of them, is fitted to each photo it is laid on.

- **The result is settings**, found once when the style is laid on, stored and editable like any others. `corrected` and
  `fitted` in `crates/color` find them from the thumbnail, for the web on the server, on the desktop in the app. Over a
  selection every photo is fitted on its own, which is what makes a series look like one.
- **First the correction:** exposure, contrast, the ends of the scale, white balance and vibrance, only as far as the
  photo lacks them. A photo that is meant to be dark or warm stays so: night, sunset, a scene of one colour. A strong
  teal or magenta is taken for the colour of the scene, never of the light. The correction can also be had without a
  style.
- **Then the style:** its change of light, contrast and colour is aimed at instead of its numbers. At least nine tenths
  of its own change of colour are kept, unless that harms skin, makes strong colours glow or loses light or shadow.
- **Skin** is told by its colour alone: a narrow range of hues, of medium strength, that covers part of the photo. The
  correction leans pink skin a few degrees to gold and lets light skin glow a little; dark skin keeps its lightness and
  becomes richer. Wood, sand and food of the same colour are taken for skin where the photo is not warm all over;
  faces in strongly coloured light are not recognised.
- **Strength** goes from the photo as it was to all of the style, `Adjustments::towards` in `crates/protocol`, tested in
  every client against `towards-cases.json`. What is the same without the style and with it stays so at every strength.
- **Kept beside the edit** are the style, its strength, what light and colour are without it and with all of it. So the
  strength can be changed later, another style takes the place of the first instead of adding to it, and the user's own
  corrections stay under both. What the user then sets by hand is set in both, so it stays exactly so at any strength
  and under another style. In an edit from before this the look counts as a style laid on exactly, all else as made by
  hand; its picture stays.
- **Exactly as it is** a style can be laid on, too. Light and colour copied from one photo to others are always exact
  and take their style along, so its strength can be changed there as well.
- **In the editor** the correction heads the looks as "Auto". Each tile shows the photo with all of its look, and the
  strength appears with the one that is chosen, always at 100 % to begin with. While the server cannot be reached or
  the photo is not ready, styles are laid on exactly and the editor says so. A wand beside the collection says whether
  the chosen style is fitted, and switches it.
- **Over a selection** the clients send a style in batches of 100 photos, which are one change to undo. Photos without a
  thumbnail are left out, named, and can be tried again.

### Presets

- A preset is light and colour under a name, never a crop or a turn. It belongs to a user, who imports, saves, renames,
  sorts and deletes it. Applying it copies its settings, with a strength from 0 to 100 % and fitted to the photo, so
  what becomes of the preset later changes no photo.
- **In the shared library** the settings, the name of what was applied and the table of an imported look belong to the
  photo, so every member sees, keeps and copies the result. The preset itself and the list it is in stay private.
- **Files:** `.xmp`, `.lrtemplate`, DNG with settings in it, `.cube` tables (1D and 3D), and ZIPs of these, up to 64
  MiB each. All are untrusted. XML with a document type is refused, so there are no entities to expand. Of a
  `.lrtemplate` only literals are read, of a DNG only the packet with the settings. Names in a ZIP are shown and never
  used as a path; the number of its files and what they unpack to are limited. A number out of its range refuses the
  preset.
- **From Lightroom** come the basic sliders of the process of 2012 and later, the point curves, the colour ranges, the
  mix of black and white, split toning, colour grading, relative white balance, texture, clarity, dehaze, and the
  vignette and the grain of the cropped photo. The parametric curve is approximated by points. Not taken are Adobe's
  profiles and the tables in them, masks, sharpening, noise reduction, lens corrections, calibration, white balance in
  kelvin, which needs the raw file, and the sliders before 2012. Each preset lists what it had of those, in the result
  of the import and later. A file with nothing usable is refused with the reason.
- **Importing a file again** adds nothing the user has already. A preset from before Elea drew a setting takes it over
  then, if that is all it lacks.
- **How close it comes:** the sliders do the same kind of thing with a similar reach, following what Adobe documents
  and what can be seen of it. The formulas are not public, and nothing here was compared with Lightroom itself. Expect
  small settings to look alike, strong highlights, shadows and colour ranges to differ, and presets built on a profile
  to miss that part. With photos before and after a preset, `ELEA_PRESET_PAIRS=<folder> cargo test -p elea-server pairs
  -- --ignored --nocapture` measures the difference (see `crates/server/src/presets/pairs.rs`).
- **Tables** of imported looks are kept by the SHA-256 of their content, once however many use them, as long as a
  preset or an entry in the history of a photo does. `GET /api/luts/{sha256}` gives them to those who have such a
  preset or see such a photo. A user has at most 5000 presets and 128 MiB of tables.

### History

- **Every edit stays in the history of its photo,** without an end date: what was saved, turned, copied, applied, reset
  and undone, when, by whom and with which settings. It begins with the original. Going back is a new edit with earlier
  settings, so whatever came since remains. A reset is an entry like the others.
- **The steps in the editor are saved with the edit,** one for each change; a drag is one. An edit brings at most 200,
  and a photo keeps 1000: beyond that, every other step of the earlier edits is left out, never what was saved.
- **Undo** takes back what a command did to photos and leaves its entry, marked. The photo then shows its last edit
  that was not undone, so an edit made since stays. Photos in the trash are undone too, so they come back as they were;
  photos the user no longer sees are left out, and nothing tells them from deleted ones.
- Steps are kept as what differs from the one before, some 90 bytes each, and an edit takes some 400 bytes besides.
- Members of the library see it, guests of an album link never. It is not synced: `GET /api/assets/{id}/edits` answers
  when it is asked for.
- When duplicates are merged, the kept photo keeps its history, and an edit it takes over becomes an entry. The history
  goes when the photo is deleted for good.

## Import from Immich

- Uses the Immich client from the desktop app (`crates/immich`) with a read-only account, so its
  guard makes changes to Immich impossible.
- Copies originals (Live Photo videos included), favourites, archive state, descriptions and albums,
  and records the Immich id of each asset. A rerun only fetches what is new or changed, so the
  import can run every night while both servers are in use.
- Everything lands in the personal library of the user whose Immich account it came from. What goes
  into the shared library is decided afterwards, by the contribution rules or by hand.
- Faces and search vectors are not imported; they are recomputed.
- An admin sets up the sources: one Immich account per Elea user, with an API key that only needs
  to read. The server checks address and key against Immich before it saves them, stores the key
  encrypted and never returns it. A key may be replaced only by one of the same Immich account.
  Deleting a source keeps what it imported. The import page of administration shows each source's last run
  with its counts and last error, and starts a run on request and follows it until it ends.
- A run lists every asset of the account, since Immich does not mark an asset as changed when only
  its description changes. It takes the account's own assets on the timeline or in the archive;
  locked assets and those of partners stay out, Live Photo videos come with their photo. It fetches
  an original only when its checksum differs from the last run's, so an asset deleted in Elea is not
  imported again while its file stays the same.
- Favourite, archive and description follow Immich only while the Elea asset still has the value
  the import last set, or already has Immich's; a change made in Elea is never overwritten. For a
  RAW and a JPEG that became one asset, it is a favourite if either is, archived if both are, and
  takes the first description.
- The albums the account owns become albums of the user; albums others share with it stay out.
  The import only adds to an album, each asset once, so one the user took out stays out. Its name
  follows Immich by the same rule as the fields, and an album the user deleted is not made again.
  An Immich album whose name Elea does not take (empty, over 100 characters) waits until it has one.
- An asset or album that fails is recorded and tried again in the next run; the run goes on. Admins
  see the last run's counts and error and can start a run; one source never runs twice at once.

## Import from Google Photos and folders

- For who leaves Google Photos: the archives Google Takeout delivers, all parts together, with photos, videos, albums,
  dates, places, captions, favourites and archive. The same way in takes any folder and ZIP or TGZ archives of
  folders, such as old disks and iCloud exports. Everyone imports for themselves, one import at a time.
- **Two sources.** The web app uploads archives as they are, or the files of a folder. Or the server reads a folder
  below `ELEA_IMPORT_DIR`, which the operator mounts, and only reads it. That folder may hold anybody's photos, so
  admins pick from it, and everyone once an admin allows it.
- **Staging on the server** rather than reading archives in the browser: one parser in Rust for both sources, a
  resumable upload, and everything after it goes on with the tab closed. It costs disk space for a while, up to that
  of the export; each archive is removed as soon as everything in it is through.
- **Nothing changes before the user agrees.** The server first looks through everything and shows what it found:
  photos, videos and albums, what is in Elea already, was deleted before, has no date, is from others, archived, in
  Google's trash, unreadable, and which parts are missing. The user decides on albums, archived photos, those of
  others and, in the shared library, where new photos go; without a choice the contribution rules decide.
- **The file wins over Google** about time and place where it is sound. Google's data fills what is missing, as
  corrections in the database; the file stays as it is. Google gives a moment in UTC, so its local time is that of the
  position, or of the server without one. Where the days differ, the report says so.
- **What is there gains, never loses.** Files are found by the matching of every upload. A photo Elea has already joins
  its album and takes a caption, a favourite, a time or a place only where it has none. What an import filled once it
  does not fill again, so what the user cleared or took out of an album stays that way, however often it runs. A file
  the user deleted for good stays out, as with Immich, and the report names it.
- **Albums:** a Takeout's albums have the title from their metadata; two of the same title stay two. The folders of
  other sources become albums only on request. A photo in a year's folder and in albums is one asset. A folder that an
  earlier import made an album of goes into that album again. When others see it by now, as members or through a link,
  the preview names it before the import starts, since they see the new photos at once.
- **Left out:** Google's trash and locked folder, names of people, comments, and whatever is neither photo nor video.
  The report lists every file that did not come in with the reason, on the page and as a CSV file.
- **Taking an import back** moves what it brought to the trash and deletes the albums it made, unless something else
  is in them. Photos that were there before stay, with what they gained, and so does one a phone or Immich has as well,
  since those rely on it. The next import brings back what was taken back.
- An import left alone for 14 days ends and its files go. A finished one can be looked up and taken back for 90 days.

## Accounts and access

- There is no open registration. The admin creates an invitation link; the invited person sets up
  their own sign-in with it.
- Sign-in with a password (Argon2id), a passkey or an OIDC provider (Authentik, Authelia, Keycloak,
  Pocket ID). Web sessions use `HttpOnly` cookies.
- **Passkeys** are a second way into the web app; the password stays. A user registers up to 10 on the
  account page after confirming it is them, and names, renames and deletes them. Signing in with one
  needs no username.
- **OIDC providers** are set up by the admin (name, issuer URL, client id and secret) and turned on or
  off. A person connects their account at a provider on the account page, or accepts an invitation
  with one, still choosing username and display name; such an account has no password until its
  user sets one. An identity is the issuer and subject, one per provider and user: no account is
  created on first sign-in and nothing is matched by email. Disconnecting a provider, deleting a
  passkey or deleting a provider is refused when an account would be left with no password, passkey
  or identity at an enabled provider.
- **Adding a way to sign in** (a passkey, a first password, a connected provider) needs the session
  to be confirmed within the last five minutes: with the password, one of the account's passkeys, or
  by signing in again at a provider the account is connected to. A stolen session alone cannot add one.
- Each phone or desktop install gets its own **device token** at sign-in, stored in the Keychain,
  Keystore or Secret Service and revocable from any client. Tokens are stored hashed.
- **Apps sign in through the browser** (OAuth for native apps, RFC 8252): the app opens a page of the
  web app, the person signs in there with any of their ways, confirms it is them and allows the
  named app, and the browser hands a one-time code back to the app, which exchanges it with its
  PKCE verifier for a device token. Apps can still sign in with the password directly.
- Every request body is parsed into typed structs and rejected when malformed; uploads have a size
  limit and are streamed, never buffered.
- TLS is terminated in front of the server (Tailscale or a reverse proxy); the server itself
  listens on localhost by default.

## Running

- One Docker image for `linux/amd64` and `linux/arm64` with libvips and ffmpeg inside, two volumes
  (originals with the database, derived files) and a single configuration file or environment.
- 4 GB of memory is the floor: images are processed in streaming mode, jobs run with a concurrency
  that follows the available memory, and ML models are chosen to fit next to everything else.
- A Raspberry Pi 5 has no hardware video encoder. Light versions are made on the CPU, one after the other and behind
  all other work, and only of videos that are not light.
- Confining the media tools (see [Confined tools](#implementation)) takes Linux 6.2 or later with Landlock. The kernel
  of Raspberry Pi OS is built without it.
- ML runs on the CPU through ONNX Runtime everywhere. Acceleration (CUDA, OpenVINO) is an optional
  image variant; inside Docker on a Mac the Apple GPU is not reachable.

## Clients

- **Desktop:** the Qt app (`apps/linux`) and its local library (`crates/library`) moved over and have the
  server as a second backend next to Immich, signed in with a device token. Store, media cache and timeline stay
  as they are; how the app syncs, sends commands and shows both libraries, its design and the performance targets
  are in [Desktop app](desktop.md).
- **iOS:** a native SwiftUI app, a full gallery for local and server photos, with the PhotoKit background upload
  extension. An upload probe on an iPhone with iCloud Photos validated it in everyday use: overnight, with the app
  never opened, each new Live Photo (HEIC and paired MOV) arrived 45–72 s after capture; each transfer took under a
  second and the extension ran about 4 s.
- **Android:** a native Kotlin and Compose app, also a full gallery, in `apps/android`; `core` is its API client and
  session, without Android, `engine` has Rust compute, `media` reads the media store of the phone, `store` holds the
  library, with the files of the phone in it (see [Photos on the phone](#photos-on-the-phone)) and the people (see
  [People on Android](#people-on-android)), and `backup` is the backup (see [Backup on Android](#backup-on-android)).
  - Signing in works as on the desktop, with the password or in the browser with an address of the device itself, so
    it needs no link that belongs to a domain. The browser opens within the app's own task, from where the app may
    bring itself back to the front. A short foreground service keeps the app from being frozen meanwhile; should its
    process end all the same, the next one goes on waiting on the same port.
  - The device token is encrypted with a key of the Android Keystore and left out of backups. Signing out needs the
    server, which revokes the token. A device the server signed out keeps its data until the same person signs in
    again, another one does or the account is removed.
  - Plain HTTP is allowed for hosts on the local network only. Android's network configuration cannot say that, so the
    address is checked in the app, which follows no redirects. Over HTTPS the app also trusts the certificate
    authorities the user has installed on the device, since a server at home may have a certificate of its own. From
    Android 17 on, the app asks for access to the local network when the server is there.
  - Photos, albums, search and library are tabs in a bar that floats over the content; everything else opens as a page
    above them.
  - A long press opens what can be done with an album, a person or a memory, in the order of the web app. On a photo it
    picks that, and dragging on picks more, as in other galleries; a finger lifted from the first one also opens its
    menu, beside which the next tap picks another photo and closes it.
- **Web:** React with shadcn/ui and Base UI, served by the server as static files. Administration is a view of its
  own: its sidebar, grouped into people and data, replaces the library's while an admin is in it, and a link at its
  top or Escape leads back.
  - **The sidebar** leads to the pages of the library and to the albums. In the account every page but the photos can be
    taken out of it, for the user in every browser; what a page holds stays, and so does its address.
  - Small marks tell which albums fill themselves and which are shared. A click on them opens the criteria or who shares
    the album.

API types are defined once in Rust; clients in other languages get them from a generated OpenAPI
document.

### Backup on Android

The user turns the backup on and picks its folders, the camera's to begin with. New photos go up before what was on
the phone earlier, over Wi-Fi unless mobile data is allowed for photos or videos.

**What Android allows.** An upload probe on a Samsung S25+ with Android 17 waited hours for new photos: after 1.5 h
without use the app was in the RARE standby bucket, where a job that wakes for new media runs three times a day off
the charger, and the probe's 15-minute job used those up. From the documentation, the sources of Android 14 to 17 and
tests on Android 16:

- A user-initiated data transfer job can only be scheduled while the app is on the screen, whatever its battery
  setting. Once scheduled it waits for its network and runs for hours, without the quota of other jobs.
- A foreground service can start from the background only when the user has set the app's battery usage to
  "Unrestricted". By then it is not needed: such an app keeps a generous job quota in any bucket and in Doze.
- Without that setting there is no way to be prompt. New photos wait for the charger or for the app to be opened.

So the app asks for unrestricted battery use, with an explanation, and works without it, only later. It has three
jobs: one waits for new media, one for the conditions under which the files left may go, and one looks every six hours
while charging in case something was missed. A backlog that is found while the app is open goes up as a user-initiated
transfer with a notification, from Android 14 on; before that in ordinary jobs, ten minutes at a time.

A process that dies while the job for new media runs leaves that job with Android, ready and never started again.
Every run therefore asks for its continuation first, and a new process asks for the job anew.

**What counts as backed up.** A file is hashed, checked against the server and sent with its last bytes held back
until the bytes read match the hash, so one that changes meanwhile never arrives whole. Without access to the location
Android hands out files without their position; nothing goes up then until the user accepts that, and those files are
sent again once access is given. The backup changes nothing on the phone, and deleting a photo there deletes nothing
on the server. What the user has removed from the phone to [free up space](#freeing-up-space) is to the backup a file
that is gone; if it comes back, its hash keeps it from being sent again.

**What is left out.** A file the user deleted for good on the server is not sent again by itself. It is listed with
those the server refused, says why, and goes up when the user retries it there, or has all of them backed up again on
the account page. Each run reports at its start and end how much is waiting, refused and left out, also when nothing is
new, so the server notices a phone that falls silent.

**Local ids.** The id the server knows an item by is a random one from the app's own record. Android's ids start over
when the media store is rebuilt and could then name another photo. The record follows an item through edits, renames
and moves, and after a rebuild finds it again by folder, name, size and time. A new sign-in is a new device and starts
a new record of what the server has; the hashes keep it from sending anything twice.

**Whose record.** The record and the settings of the backup belong to the user who is signed in. They stay while the
server has signed the device out, and are deleted when the user signs out or someone else signs in.

### Photos on the phone

The Android app shows what is only on the phone among the photos of the server, with a small sign for "not backed up
yet", so a photo is there as soon as it is taken, offline too and with the backup off.

- **Which folders:** those the backup takes, the camera's to begin with, also while it is off. What the timeline shows
  is then what is or would be backed up, and the pictures of chats stay out of it.
- **One entry per picture:** a file whose SHA-256 the server has, in any resource of any asset the user can see,
  archive and trash included, is that asset. Every other one is an entry of its own. Only files as long as a resource
  of the server or as another file need to be read for that. One that may be on the server is left out until it has
  been. Copies on the phone are one entry, and so is a photo with its RAW or video of the same name. The photos of a
  burst are entries of their own until the server has stacked them, since the app does not read burst ids.
- **Nothing moves when it is backed up:** the capture time is read from the file by the rules of the server, and the
  asset takes over the key of the file, so selection, viewer and scroll position stay with the picture. A video with a
  position is placed in the time zone of the phone, since the app has no map of time zones.
- **What can be done:** sharing, and deleting where the file is, which goes through Android's own question and trash
  and says that it is the only copy. Everything else needs the server and is not offered until it has the photo; the
  bar says so. Android 10 offers no deletion: it forgets the file but leaves it in place.
- **Pictures** come from the phone, also for assets of the server that are there unchanged. Without access to
  locations Android hands out files without their position, so a photo another device uploaded whole shows twice until
  that access is given.
- **Motion** plays from the phone as well, offline too: the clip inside a motion photo, which the app finds by the
  rules of the server, or the video next to the photo.

### Freeing up space

The one place where the app removes files from the phone because the server has them. It starts only from the page of
the backup, never by itself, and nothing but Android's own question to the user deletes anything.

- **What is offered:** photos and videos whose every file the server has, older than what the user keeps (7, 30 or 90
  days, 30 to begin with, or nothing) and, unless switched off, not a favourite of the phone's gallery. The user looks
  through them and leaves out what should stay. Nothing is offered without access to all photos and their locations,
  since the app could then neither see what belongs together nor read the files as they are. Files in Android's trash,
  not yet complete or on a card that is not in are not offered either.
- **What belongs together** goes together or stays: files of one folder with the same name but for the ending, so RAW,
  JPEG and the clip of a Live Photo. A motion photo is one file.
- **What counts as safe:** the local copy of the library only suggests. Before the question every file is read and
  hashed once more and must be what it was, and right before the question the server confirms each hash
  (`POST /api/uploads/confirm`, see [uploads](uploads.md#before-removing-a-file)): it is an original of a photo the user
  sees, outside the trash, and in the storage in full length. The media store must also list the files as they were
  read, with nothing new next to them. Whatever fails one of these stays, and the user is told how many and why.
  Without the server nothing can be removed.
- **What is left to chance:** Android's question takes no conditions. An app that changes a file while the question is
  on the screen changes one that is then deleted. The confirmation does not hash the original on the server again; the
  regular check of the storage does.
- **Afterwards** the app looks which files are really gone and says so, with the space they took. What was asked is
  written down before the question shows, so this also holds after the app was ended. More than 2,000 files are asked
  about in several questions; refusing one ends it.
- **In the timeline** nothing moves: the entry is the asset of the server before and after, and only loses its file.
- **Android 10** forgets a file without deleting it when an app asks for its removal, so there it is not offered.

### Shared from other apps

Other apps can hand photos and videos to the Android app through Android's share menu. The user says whether they go to
the personal or the shared library and, if they like, to which albums, also a new one.

- **A copy first:** what another app shares can be read only while the page is open. The app therefore copies it at
  once into a directory of its own, and sends nothing before the user has said where it goes. The copy goes when the
  server has the file and it is where it should be, when the user leaves the page or signs out, and at the next start
  of the app if it was never sent. 200 MB stay free on the phone.
- **Nothing is believed:** what a file is, its size and its hash come from its bytes. The name another app gives is
  only shown and sent along; the copy has a random one. Paths and files of the app itself are refused, or another app
  could have it upload what is none of its business.
- **The queue is that of the backup:** the copies are files of its record, with resumed uploads, the conditions of the
  user and the jobs that go on when the app is closed. They are sent with the backup off too, and then alone. After the
  upload the app moves the photo to the shared library if need be and adds it to the albums, and repeats what fails
  until the server has answered.
- **What is there already** is not uploaded again but moved and added to albums as chosen. What is in the trash stays
  there, and the user is told. The local copy of the library decides that, after a sync of three seconds at most; a
  file it does not know is recognised by the server.
- **Places:** Android leaves the position out of photos of its media store unless the app may read it. The page says so
  and asks for that access. What other apps strip themselves is gone.

### App lock on Android

Whoever wants to can lock the Android app, in its settings. It then opens with a fingerprint or a face, as the phone
offers it, or with the phone's screen lock. It is off at first and belongs to the phone, not to the account.

It is a lock against somebody who holds the unlocked phone, **not encryption**: the photos on the phone lie where they
lay before, in the store of the app and in the phone's own gallery, and whoever knows the PIN of the phone opens the
app too.

- **When it locks:** at every start, also after Android ended the app, and once the app was away for a minute, or as
  chosen at once, for 5 or for 15 minutes. A minute is enough to share a photo or to copy a code, and too short for a
  phone left on a table. Away means that no page of the app is on the screen. Turning the phone, a permission, the share
  sheet or Android's question before deleting are not; another app is, and so is the browser while signing in. The time
  is that since the phone started, which nobody can set.
- **While it is locked** the pages are not there at all, rather than covered: nothing is behind the question, for
  TalkBack or in the overview of recent apps. What was asked for meanwhile, a memory or a photo of the widget or what
  another app shares, opens afterwards, and an edit goes on where it was. Backup, sync and waiting changes go on.
- **Turning it on and off** needs the finger as well. Signing in opens the app, since it shows who somebody is.
- **Without a screen lock** on the phone it cannot be turned on. When the screen lock is taken away later, which needs
  its PIN, the app says that its lock no longer holds and opens with a button: nobody loses their photos by it, and
  nothing looks locked that is not. With a new screen lock it holds again.
- **Outside the app:** the notification of memories shows no photo, year or number while the lock is on. The widget goes
  on showing photos, since somebody put it there on purpose; the settings say so.
- **Before Android 13** an app can only keep its picture out of the overview by forbidding screenshots, so there are
  none of the app while the lock is on. Later versions tell the two apart.

### Menus and shortcuts of the web app

- **One definition** says what can be done with photos, in which order and with which key. The menu of a tile, that of
  the photo in the viewer, the "…" of the viewer and of the selection bar and the buttons beside them are all made from
  it. What makes no sense for the photos is left out; what the user may not do says why.
- **Groups:** open; favourite and album; edit and correct; ways to look at it; archive, library and download; trash,
  last and apart. What is needed less often lies one level down. Only what is used all the time is a button as well:
  in the viewer favourite, edit, album, trash and info, and the text of a photo that has some.
- **The same by every way:** a right click, a long press, the menu key or Shift+F10 and "…" open the same entries.
  Nothing is behind a right click or a key alone. In fields and over selected text the menu of the browser stays.
- **Where there is a menu:** albums, in their list, in the sidebar and on their page, and the heading over them there;
  people, on their cards, on their page, in the info and by the names on a photo; the photos of a stack; suggested
  duplicates and each photo of them; links; uploads; and in the settings users, sign-in providers, passkeys, Immich
  accounts and presets. In the sidebar Photos takes uploads, Albums makes a new one and Trash is emptied. Places and
  memories only open, so their links keep the menu of the browser with its new tab.
- **Emptying the trash** counts first and says how much goes for good. What others added to the shared library stays, and
  so does what arrives in the trash while the question is open.
- **The same keys everywhere:** they act on the photo in the viewer, on a selection and, without one, on the focused
  tile. `?` lists those of the place one is in. A key that can turn, copy or paste nothing says why.
- **Select all** (Ctrl or Cmd+A, or the button in the bar of a selection) means every photo of the grid. What is not
  loaded yet is loaded first, and only then, all at once, is anything picked: when something cannot be loaded nothing is,
  so an action never touches less than the bar says. Escape stops the loading and clears the selection. In fields,
  dialogs and over marked text the key stays the browser's.
- **Light and colour** are copied with C and pasted with V, or with Ctrl or Cmd as text is, which keeps its keys while
  some is selected. The editor copies what it shows and pastes as one step. What was copied stays in the storage of the
  browser, for all tabs, until the user signs out. Turn and crop belong to one photo and are never copied.
- **A video** has its speed on a button, from half to double, which goes with the video and is not kept. Shift and the
  arrows, or a double tap at its left or right, jump 10 seconds; J and L are not free, as letters act on every photo.
  Space plays and pauses, `<` and `>` change the speed. The rest is left to the controls of the browser.
  The still stays until the first picture is there. Beside the speeds is the choice of the original quality where the
  light version stands in for an original the browser decodes; it goes on at the same place and holds for that video
  until the viewer closes.
- **The info** goes from what people look for to what they rarely need: caption, people, when, where, then camera and
  size in two lines, the edit, the library and the files, folded up when there are many. No fact is told twice.

### Order

- **Photos** go by when they were taken, or by when they were added; the headings then say so. The favourites, the
  archive, places and people always go by when photos were taken, [collections](#collections) too, except what was
  added or edited last.
- **An album** goes from its oldest photo to its newest, the other way round, or by what was added last, in the grid, the
  viewer and the slideshow. A smart album has no moment of adding, so it takes the arrival in the library. A link shows
  the oldest first.
- **The list of albums** goes by when they were created, by name or by the newest photo, in the sidebar as well.
- Each is a view of one browser, computer or phone, for every album of its own, and changes nothing for others. The
  desktop app and the Android app have the orders of an album; their photos go by when they were taken, the list of
  albums on Android by when they were created and on the desktop by the newest photo.

### Slideshow

The web app, the desktop app and the Android app show the photos and videos of a timeline, an album, a person, a memory
or a search one after the other on the whole screen, in the order of that place; the web app those of an album link as
well. On the web and the desktop, S starts it from the photo in the viewer or in focus, or else from the first one in
view; of several picked ones it shows only those. It is in the menus as well. On Android and the desktop a button at the
top of the page starts it the same way, and on Android the menus.

- A photo stays for 5 seconds unless another time is chosen, which the browser, computer or phone remembers. The next one
  fades in once it is decoded, or simply appears with reduced motion. After the last it starts over where it began.
- A video plays to its end with its sound, or without where the browser asks for a click first. A Live Photo moves once,
  but not with reduced motion. A video that is not ready yet shows its still like a photo. Edited photos show edited.
- What cannot be loaded is passed over; after three in a row it stops and says so. The desktop app goes on with the
  pictures it keeps, small ones as well, and says so only when it has none.
- It keeps the screen on while it plays and waits while its tab or the app is hidden. When it ends, the viewer or the
  grid is at the photo shown last.
- On Android a tap pauses it and goes on, a swipe to the side leads to the next or the previous one, and a swipe down or
  Back ends it. The controls hide after a moment while it plays, but not with TalkBack.

### Names on a photo

The viewers of the web app and the desktop app show who is who on the photo itself. A photo opens without any of it: the
mouse over a face brings up its frame and a tag with the name, which opens the same actions as the list of people in the
info, and pointing at somebody in that list shows where they are. N shows all of them until the viewer closes, as do the
menu on the web and a button on the desktop. A tag goes next to its face, clear of the other faces and tags; in a crowd
the faces without room for one are buttons themselves on the web and show their name when pointed at on the desktop.
Album links show neither names nor frames. Whoever the crop of an edited photo leaves out has no frame, but stays in the
photo for the People pages and in the info, which says so. While the original shows there are no frames, as the faces are
elsewhere in that picture.

The other apps get marked faces through the sync as they are and need no change to show who is in a photo. To offer the
same they need:

- **Frames:** the place of each face is in the sync, in parts of the picture shown, so of an edited photo as edited. A
  face without width or height is cut away and gets no frame.
- **Adding:** `addFace` with an id the app makes, then `createPerson` or `assignFaces` with that id, so it can wait
  offline like other changes. `place_taken` means that somebody marked that person meanwhile: the app takes its frame
  back, with what it said about it, and says so.
- **The picture meant:** both `addFace` and `moveFace` carry the `geometryId` of the rendering the app showed, none when
  it has none or for the photo as its file is. It names turn and crop and stays when only light and colour change.
  `picture_changed` means that the photo was turned or cropped since, also while the app was offline: the place is
  wrong now, so the app takes the frame back and lets the user place it anew.
- **Moving and removing:** `moveFace` and `dismissFace`. Whether a user drew a frame is in the details of an asset
  (`drawn`), not in the sync; an app that offers moving offline needs it there first. A cut-out changes with its frame,
  so an app that keeps cut-outs has to fetch it again once the place changes.
- **Undoing:** `undoPeopleEdit`, as for every change of people.

The Android app does so. A photo opens without names: a button in the viewer shows them until the viewer closes, along
with the bars, and the info can point at a single face. Somebody is added by a tap on their face, and the frame then
fitted by its corners; two fingers move the photo below it. A screen reader puts the frame down, moves and sizes it with
actions instead.

### Text in photos

The web app opens a photo without it. A photo with text has a button for it, W does the same, and it then stays on for
the next photos until the viewer closes. The photo dims but for the lines, whose text is selected right on it, turned,
slanted or zoomed as it may be: with the mouse from character to character, with a finger by holding a word, or all with
Ctrl+A or "Copy all text". What is copied has a line for each row of the photo. Pages, e-mail addresses and phone
numbers are links; a page opens only over `http` or `https`, and a row of digits is a phone number only when it is
written as one. A right click on text opens the menu of the browser, everywhere else that of the photo. After a search
the words found are marked at once. While the original of an edited photo shows, the text is that of the original, with
what a crop cut away; that of a photo edited on a phone shows none, since only the edited file was read. In the results
of a search, a photo found by words says at its foot which and where they are from: the photo, its caption, the name of
its file or its camera. A line above says when only these were searched.

The server reads the text; an app needs none of it in its store, and the sync carries none.

- **Searching:** the answer of the search says for which rows of text a photo was found and where each is from. An app
  shows the first below the photo or in place of its caption, with the found parts set off, and searches its own store
  by names as before.
- **Selecting:** when a photo is opened, the app asks for its text and offers to show it if there are lines. It lays each word
  into its rectangle: the line runs from the first corner to the second and is as high as the way to the fourth; the
  words are parts of its length. The place moves with zoom, and an app that draws an edit the server has not drawn asks
  for the untouched photo and maps the corners itself, as it does with faces.
- **On the phone:** Android and iOS can read text themselves. For photos not backed up yet an app may use that; for the
  others the server's text is the same on every device.

The Android app does so with the server's text alone. A photo with text has a round button for it above the actions,
which shows the same as in the web app and stays on until the viewer closes; it takes the place of the names, since both
would lie on top of each other. Holding a word selects it, the handles move the ends from letter to letter, and the bar
of the system copies, shares or selects all. A tap opens a link or, with something selected, ends that; everything else a
finger does moves the photo as before. A screen reader gets one node for each row. The app asks for the text once a
photo was looked at for a moment and keeps it in memory while the viewer is open, so offline, on an older server and
with the recognition off there is no button and nothing is said. In the results of a search the row stands at the foot
of the tile, and what is around the words found makes room for them. The same button frames the QR codes of a photo. A
tap on one shows what it says, and "Open page" there hands the address to the app the phone opens links with.

So does the desktop app. The button is among those of the viewer, W does the same, and next to it "Copy all text" shows
while the text does. With the mouse it is as in any text: a drag selects from letter to letter, a double click the word,
a triple click the row, and Shift extends the selection; Ctrl+A and Ctrl+C are for the text while it shows, and Esc ends
a selection before it closes the viewer. A click opens a link, and a right click has what else can be done with it. The
button also frames the QR codes of a photo, and a click on one shows what it says.
Beside the letters the photo moves and zooms as before. What the desktop draws itself, an edit still on its way to the
server or the original, has its text where it belongs. In the results of a search the row stands at the foot of tiles
wide enough for a word.

### People on Android

The app keeps the people and faces the sync carries, so who is in a photo and which photos show somebody are there
offline. An app that skipped them before syncs from the start once; until that is through, what it had stays in place
and changes that wait for the server are kept.

- **Offline:** names, hiding, the cover, which face is whose, and adding, moving and removing frames wait for the server
  like other changes, and so does undoing them. So does a new person, whose id the phone makes: what is said about them next can refer to it. What the
  server refuses is taken back and said.
- **Only with the server:** merging two people and saying that they are not the same. The server alone knows who both
  are by now, and a merge it refused later would have to be taken apart along with everything said since. Its
  suggestions are not synced either. The app says so where it matters.
- **Drawn frames:** the sync does not say which frames users drew, so without the server the app offers to move only
  those drawn on this phone.
- **Pictures of faces** are in the app's cache of images, which the server's cut-outs fill, and in no backup of the
  phone. Until the server has heard of a frame, the app cuts the face out of the photo itself. Each goes with its face, all of them when the server deletes the faces of a library or the user signs out.
  Nothing about people is written to the log or a notification.

### Shared and smart albums on Android

Albums somebody shares with the user and albums that fill themselves stand among the others, and say whose they are,
with how many people they are shared, and that they are smart. The app reads them from the server, since the sync does
not bring them, and keeps the list and the albums opened before for offline.

- **What the album alone leads to** shows when it was taken and who added it, never where or with what. It can be saved
  or shared when the server allows it, and taken out by who added it and by the owner; nothing else is offered. A photo
  that is in one of the user's libraries as well is an ordinary one.
- **Up to date:** an open album is read again whenever the server tells of a change. The others follow when they are
  opened, or at once when they were read before.
- **Once sharing ends,** the entries, their thumbhashes and all pictures the app fetched for them are deleted as soon as
  the phone hears of it, also while a picture is still on its way. A phone that is offline hears of it when it reaches
  the server again. What another app was given before that is that app's; the copy the app made for it goes after
  a day.
- **Offline:** adding photos to an album and taking them out wait like other changes; a refusal is taken back and said.
  Sharing, roles, downloads and leaving need the server, so nobody believes an album is private while that waits.
- **Notices** say who shared an album, also to somebody who is in no shared library.
- **Criteria** of a smart album are made and changed as on the web, with what they would show below them, and need the
  server. Saving sends back what the app does not know in them as it came, and names it among the criteria. An album
  whose rule has a newer version than the app knows can only be changed in the browser. The filters of a search begin
  a new album as on the web, which leaves its words behind and says so.
- **Links** are made, listed, changed and revoked with the server alone. The page of an own album says how many there
  are and how many have expired, once the server has answered. Guests can be let add photos.
- **What guests sent** has a page in the library, by batch as on the web, once guests may add photos or something is
  left of theirs. Accepting, declining, putting back and deleting need the server and never wait on the phone: when an
  answer gets lost, the app asks for the list again and shows what the server says. The pictures are kept in memory
  alone, so nothing of a stranger's outlasts the app or a sign-out. Unlike on the web, a video shows as a still with its
  length until it is accepted: the web leaves the guest's file to the browser, which seals it off, while a player on the
  phone would open it with the rights of the app.
- **The cover** is chosen from the menu of a photo, waits offline like other changes and can be left to the server
  again.
- **The order** of an album is the phone's own. By what was added last it goes without months. For albums the sync does
  not bring, only the server knows that order: the app asks for it while the album is open and keeps it for offline.

### Collections on Android

Collections have a page in the library, with the names, groups and rules of the web. The app tells them from its own
store, so they are there offline, and an edit that still waits counts as one.

- **After an update** the app fetches the library once more, since its store does not know yet what belongs to them.
  Until then the page says so, and never that there are none. The photos, what waits for the server and the pictures on
  the phone stay as they are; a fetch that breaks off goes on where it stopped.
- **An older server** does not tell what belongs to them. The page says that, the search and smart albums do not offer
  collections, and the app asks again after each sync.
- **Files only on the phone** belong to none until they are backed up, as they have no place or people either.
- **What was added or edited last** goes by that time, and its months say so.
- **What photos show** the app knows from the sync, so these collections are there and counted offline, too. "Not a
  receipt" and "Recognised as…" wait for the server like other corrections, and each can be undone. How far recognising
  is only the server knows: the page asks while it is open. Without an answer it says of none of them that it is empty.
- **Pinned** things stand above the groups. Holding a tile pins it, moves it forward or back or takes it away; the pages
  of what can be pinned have a button, the menus of albums and people an item. All of it works offline: each step waits
  in the queue on its own and is laid over the list the server last told, so a pin from another device stays. The
  favourites and places have an icon there, everything else its picture. An older server offers no pinning.

### Corrections on Android

The info sheet corrects a photo, the menu of a selection many, in every grid but the trash. The first and last result
are shown before saving, and the message after it offers the undo.

- **Offline:** setting, shifting and removing wait for the server like other changes, since the phone knows what comes
  of them: the timeline with its months, memories, places and the map follow at once. A shift is by a difference, so
  what somebody else corrected meanwhile is shifted too. The undo waits as well and shows the old value until the
  server answers. What the server refuses is taken back and said.
- **Only with the server:** the reset, as only the server knows what the files say. The app says so and leaves the
  question open.
- **Names of places** are the server's. A place found by its name shows that name at once; a pin shows its coordinates
  until the server has named them, and the app says so. The search asks the server; without it only places the library
  already has are found.
- **Only on the phone:** what is not backed up cannot be corrected, and the app says why. A correction that waited for
  the backup would leave the phone showing another time than its file for as long as the backup is off. No file on the
  phone is ever written to, and a copy of a corrected photo on the phone does not bring its old time back.

### Editing on Android

A photo opens in the editor from the viewer; a selection is turned and gets a look from its menu. The crop stays in
the middle while one finger moves the photo below it and two enlarge it, its sides and corners are dragged, and a
ruler straightens. An icon beside the angle opens the two sliders of the [perspective](#perspective), if the server is
new enough to draw one. While the crop, the ruler or one of these sliders moves, a grid lies over the photo. Under a
finger the ruler and the sliders tick at even marks, and stronger where they change nothing and at their ends. So does
a free crop that meets one of the usual ratios, and a point of a curve that is set, removed or stopped. A screen
reader finds each side of the crop as a slider and moves the crop with actions. A floating bar leads to crop, looks,
light and colour. Light and colour have a slider for each setting: one at a time below the photo, which is what one
looks at, and all of them beside it on a phone held sideways. Two taps on a slider or one on its number set it back.
The tone curve, the colour ranges and the grading come after the sliders. A finger drags a point of the curve or, where
nothing has to scroll, the curve itself; a tap sets a point and a second one takes it away.

- **The photo is a slider:** one finger that goes sideways over it changes the chosen setting, or the strength of a
  look, from the value it has. The width of the photo leads from one end to the other. Further than 48 dp up or down
  from where it began the finger changes it in finer steps, half as much at 112 dp and an eighth at the least. One
  swipe is one step of the history. A finger that lies still for 250 ms has the photo show without light and colour; one
  that moves 2 dp meanwhile does not lie still, so the photo does not flash as a swipe begins. The curve, the colour
  ranges and the grading have no single setting that is chosen, so a swipe does nothing there. A swipe from the edge of
  the screen is Android's. The sliders stay, for screen readers and for whoever likes them better.
- **Two fingers move and zoom the photo**, one never does, in every part but the crop, which has gestures of its own. A
  second finger within 300 ms takes back what the first one changed, without a step of the history and without a tick.
  Two taps show a pixel of the photo as one of the screen, and two more all of it.
- **Full screen** leaves nothing on the photo and hides the bars of the system. A photo that is wider than high turns
  the phone's screen, also where that is locked, with the parts at the left and a list of settings with their values
  at the right; the photo gets the full height. An upright one keeps one row of controls below it. Everything of the
  editor is there: the curve, looks, the crop and the history take a wider column, to which the photo glides. While a
  finger swipes, all but the photo, the name, the value and a scale fades. The same icon, the back gesture or turning
  the phone back leads out. The orientation is given back on each of these ways, and at the next start if Android ended
  the app meanwhile. A line says once that the photo can be swiped, until somebody has.
- **[Masks](#masks)** lie on the photo with handles for one finger, which takes the closest one within 28 dp or the line
  of a shape within 20 dp; anywhere else it swipes the chosen setting of the mask. While the brush is on, one finger
  paints instead. Two still move and zoom, and a second one within 300 ms takes back the shape or the stroke. The area
  shows in red while a shape, a stroke or the brightness range changes, and on demand. A screen reader finds each handle
  and moves it with actions.
- **Enlarged, the photo is sharp:** the editor works on the preview with 2048 pixels, about 11 MB. Once the screen would
  show more, the part in sight and half as much again around it is read from the file on the phone or the server's
  original, in no more pixels than the screen needs and at most 32 MB or a 256th of the phone's memory. Tables and maps
  for light, clarity and texture stay those of the preview, so nothing but the sharpness changes. The part goes when all
  of the photo has shown for ten seconds, or when Android wants the memory. Before Android 13, and for files Android
  reads only as a whole, it is all of the photo within the same limit. RAW files stay at their preview.
- **Offline:** edits, turns and the way back to the original wait for the server like other changes, and so do their
  undos. The phone draws the picture itself meanwhile, by the same numbers as the server: from the server's picture
  turned if that is all there is to it, else from the photo without its edit, which it takes from its cache, its own
  file or the server. The grid, the viewer and the faces follow at once. The server's own picture takes its place.
  What was loaded of a photo before its edit stays in use, so another look can be fitted to it without a network.
- **An edit the server refuses** as the photo was changed elsewhere meanwhile is not lost in silence: the app says so,
  at its next start if nobody was looking.
- **What the phone drew is a preview.** Sharing such a photo waits for the server, whose file would still show what the
  edit takes away, and so do adding and moving frames of faces.
- **Light and colour** set elsewhere stay when a photo is turned, cropped or straightened here, down to settings the app
  does not know. A new crop is cut from the server's picture, which has them, if that shows all of it; else the phone
  gives them to the photo itself, which it reads at no more than 12.6 megapixels. It keeps the tables of imported
  looks that it has shown. Without the table, or with a look only a newer version knows, the photo is drawn without light
  and colour until the server has drawn it, and says so; the editor shows it without the look.
- **Looks and presets** show as tiles of the very photo, one group of presets at a time, as on the desktop: fitted on
  the phone by `crates/editing`, offline too, as soon as a tile comes into sight. They are fitted by the server's
  thumbnail, or by the photo itself where there is none. The list of presets is kept for when the server is away.
  Saving light and colour as a new preset needs it; presets are imported and sorted in the web app.
- **A look over a selection** is chosen on the first photo of it, then fitted to each by the server's thumbnail in
  `crates/editing`, two photos at a time. All of them are saved at once at the end, so whoever stops it or an app that
  Android ends leaves nothing behind. The server gets the look in commands of 100 photos and fits it itself, which gives
  the same settings and replaces those of the phone. Undo takes back all of it, sent or not. Videos and photos edited by
  a newer version are counted as left out. Photos whose thumbnail nobody has are named and can be tried again; those the
  server has none of yet leave the command, which goes again for the rest. Where a photo cannot be turned, for being only
  on the phone or somebody else's in an album, it gets no look either.
- **Light and colour are copied and pasted** from the menus of a photo and of a selection, with the style in them and
  never with crop or turn. What was copied is kept in memory until the app ends or the user signs out, as somebody else
  of the household may sign in next. Nothing is fitted, so a command to the server holds up to 1,000 photos, and a photo
  edited by a newer version keeps the settings this one does not know.
- **The history** opens from the menu in place of the controls, so the photo stays in sight and shows what is tapped. It
  has the same words as on the desktop, from the same crate, and a picture of every state. A step since the photo was
  opened shows again; something saved earlier becomes a step of its own, which undo takes back, and nothing is saved
  before "Save". What was saved is asked for each time, so offline there are only the steps. The steps wait with the
  edit for the server, and an edit the server refuses with them goes again without them.
- **While a slider moves,** `crates/editing` makes a table with 33 steps a side for each frame, and a shader looks the
  photo up in it. Before Android 13 an app has no such shader: there the processor draws the photo with at most a
  megapixel and a table of 17 steps. Once the finger rests, both use the table of the server. A photo in Display P3 is
  developed as such from the phone's own file; the server's preview of one is in sRGB, so the strongest colours of a
  photo that is not on the phone show less exactly until it is saved. That is still open.
- **Other settings of a newer version** stay too. Turning keeps them, as the server adds the turn to what it has. The
  editor does not open such a photo, since it could not show what it saves; it says so and offers the way back to the
  original.
- **The original for comparison:** holding a finger on a photo shows it as it was taken, for as long as it is held; a
  tap on "Edited" at the top switches to it and back. Enlarged, it shows the same part as large, and can be
  moved on to what was cut off. It is the same picture the web app shows as the original, from the cache, the phone's own file or the server,
  and loaded ahead; until it is there the edited photo stays. A photo that is not edited says so. On a photo with
  motion, holding it plays that, so there it is the button alone.
- **Only on the phone:** what is not backed up cannot be edited, and the app says why: the edit belongs to the asset,
  which does not exist yet. No file on the phone is ever written to.
- An editor left by the back gesture asks before it drops changes, and one that Android ended comes back with its steps.

## Implementation

Choices made when building stage 1, with the reason for each.

- **Store:** `rusqlite` with bundled SQLite. Blocking calls run on Tokio's blocking pool, through
  one writer connection and a few readers. Migrations are numbered SQL pairs (up and down) embedded
  in the binary; a test migrates a database from every earlier version and back. Commits use
  `synchronous = FULL`: a phone may delete its copy once the server confirmed, so a confirmed write
  must survive a power loss.
- **Ids:** UUIDv7 as text, so ids sort by creation and can be made on the client for commands.
  Times are stored as Unix seconds and sent as RFC 3339 in UTC.
- **Library access:** every library lists its members, and a personal library has its owner as its
  only member, so the libraries a user may see are one lookup for every query.
- **Media tools as subprocesses:** `vips` for images, `ffmpeg` and `ffprobe` for video, `exiftool`
  (kept running with `-stay_open`) for metadata. A crashing decoder cannot take the server down, its
  memory is returned when it exits, and no C library is linked into the server. `exiftool` is the
  only reader that knows the Apple maker notes (Live Photo content id, burst id) and RAW formats.
- **Confined tools:** a tool runs as the user of the server and would reach every photo, the database and
  `secret.key` through a hole in a decoder. So each starts through `elea-confine`, a small program installed beside
  the server, which gives up everything the tool does not need and then becomes the tool:
  - Landlock leaves it the files it works on, read-only, a new empty directory for what it makes, and the programs,
    libraries, fonts and settings of the system. The server takes the results out of that directory. seccomp refuses
    sockets of every kind, signals to other processes and changes to the mode, owner, times and attributes of files.
    None of this needs privileges, a user namespace or a setting in Docker.
  - Files of the household are treated like those of guests: they come from messengers and the web just as well.
  - What a process may read is settled when it starts, and starting `exiftool` takes some eighty milliseconds, so one
    process reads many files: each up to 64 MiB is copied into a directory of its own, where no other file is, and
    after 100 files a new process takes over. That directory is in `tmp/` beside the originals, where Btrfs and XFS
    share the content instead of copying it. Larger files and those of guests get a process each.
  - What the tools make for the server is made in `tmp/` of the derived directory, which only the start of the server
    empties: the commands beside it, such as an export, leave it alone. So half a video goes with the next start after
    a crash. An export writes time and place into its copies in the target and removes its own leftovers there.
  - At its start `elea-confine --check` tells the server what the kernel and the container enforce. Only all of it
    counts as confined. Otherwise the tools run with what there is, the server warns in its log, and admins read it
    beside the switch for guests.

  | Kernel | What holds |
  |---|---|
  | Linux 6.2 or later with Landlock | all of it |
  | Linux 5.13 to 6.1 with Landlock, such as Debian 12 | all but one thing: a tool taken over could empty files, so it does not count as confined |
  | Without Landlock: older, built or started without it, as Raspberry Pi OS is, or behind a container runtime that refuses it | no network and no signals, but every file of the server is within reach |

  What stays open even with all of it: a tool can find out whether a path exists and how large the file is, use up
  memory and processor time until its time limit, and lie about the file it reads; an `exiftool` taken over sees and
  can misreport the files after it, 100 at most; and a hole in the kernel itself leads out.
- **Image:** Debian trixie with its own vips 8.16, ffmpeg 7.1 and exiftool. vips reads HEIC and AVIF
  through libheif, RAW only through ImageMagick's libraw coder: RAW files it decodes are opened with
  `magickload`, because vips' TIFF loader also takes TIFF-based RAWs (NEF, CR2, DNG, ARW) and
  returns only their small embedded preview. The server is cross-compiled for arm64 rather than
  built under emulation.
- **Derived files:** thumbnails fit 512 px, previews 2048 px, both JPEG, which every client decodes
  fastest. Light versions are named by the hash of the video
  they come from, so an edit gets its own, and by how they were made, so all are made again when that changes; the old
  one stays until the new one is there. An empty file marks a video that is light itself. The pictures of an edit made in Elea carry an id that is new with every
  drawing, and the old ones go once it is done. The untouched photo beside the edit of a phone gets a preview when
  a client first asks for it. They live at
  `assets/<last two hex digits of the asset id>/<asset id>/`. A missing one is queued again when a
  client asks for it.
- **Light** is H.264 with 8 bits and 4:2:0 in SDR and AAC or no sound, in MP4 or QuickTime with the index in front, at
  most 12 Mbit/s: every client decodes it, and a connection of 20 Mbit/s brings it 1.6 times as fast as it plays. In a
  file of up to 4 MB the index may come last, since its end is there about as soon. Anything else is transcoded to at most
  1080p and 60 frames a second, tone-mapped to SDR, at constant quality with a bound of 8 Mbit/s, 5 for 720p and 2.5
  below, and a key frame every 2 seconds for jumps. Metadata such as the place is left out, since visitors of links get
  this file. A picture that is light already, with key frames at most 3 seconds apart, is copied and only the rest made
  new. A job at the lowest priority looks for videos without a light version whenever the server starts.
- **Transcodes beside other work:** ffmpeg runs with the lowest priority, at most one transcode runs that nobody waits
  for, and all of them leave a place for other jobs, or one job runs beside them where there is only one place. Opening
  a video whose light version is missing moves that to the front; on a machine with one or two places
  it still waits for the transcode that runs.
- **Video playback:** `GET /api/assets/{id}/video?quality=light` gives a light video or, while it is made, `202` with
  `Retry-After`; it never changes to another file while a video plays, as `<video src>` could not tell. Without
  `quality` a client gets the original when it decodes the codecs it names in the URL, since `<video src>` sends no
  headers, and the light version otherwise, as before there was a choice. So a client plays the light address, takes
  the other one while that has nothing, and waits only if it cannot decode the original either; it asks nothing before
  it plays. `Elea-Has-Light-Version` on an original tells a client that shows the light one that there is a better one to
  offer. `ETag` tells the files apart: with `If-Range` or `If-Match` a client never mixes two of them. Probes are kept in
  memory by hash, so range requests do not rerun ffprobe. An asset that shows a photo plays the motion video of its Live
  Photo, one edited on the device before the original.
- **Motion photos:** the server keeps only where the clip lies, its offset and length, and serves that range of
  the original: a second copy of a clip of several megabytes per photo would buy nothing, and the original never
  changes. ffmpeg reads the same range through its `subfile` protocol for probes and transcodes. No offset is
  trusted: an MP4 must begin there and end within the file, with its index and media data. A job looks through the
  photos stored before the server knew motion photos. It reads the kept metadata and opens only files that
  speak of a video; one it cannot read is tried again an hour later.
- **Storage:** an incoming file is staged in `tmp/` beside the originals, hashed while it streams
  and `fsync`ed; `tmp/` is emptied at start-up. Moving into place never replaces a file, and every
  decision of an import runs in the one write transaction, so two uploads of the same file at
  once make one blob and one asset.
- **Resumable uploads** follow the current draft's wire format. hyper cannot send `104`, so a
  client creates an upload with `Upload-Complete: ?0` and appends with `PATCH`. Parts are written
  to `uploads/<id>` beside the originals, which start-up keeps, and the bytes of a broken append
  are kept. The newest request for an upload stops an older one still writing. An upload belongs
  to its user and device, holds the answer of its import for repeats, and is removed a day after
  its last request by a job that looks again when it was used meanwhile.
- **Files of guests** are rows of `guest_files` in batches of `guest_batches`, apart from `assets`, with their bytes in
  `guests/<file>` beside the originals and thumbnail and preview in `guests/` of the derived directory. They arrive
  through the resumable upload. Whoever takes one in links the file into the originals, so that needs no second copy and
  works on a full disk, and it is placed in the library in the transaction that forgets the row. It is never paired with
  a photo of the owner. The daily tidying brings rows and files back together after a crash.
- **Imports of archives and folders:** uploaded files wait in `imports/<import>/<file>` beside the originals, through
  the resumable upload; the names are only rows. `import_entries` has a row per file found, with its outcome, which
  is written in the transaction that places the file. A run goes over what has no outcome yet, so it is the same after
  a pause, a crash or a full disk. One import works at a time on the whole server, the others wait.
- **Reading a Takeout:** JSON files are told by what is in them, since their names are translated and cut to 46 or 51
  characters. They join their photo by title, then by the forms Google cuts and numbers names in, across all parts;
  an edited version joins its original by the known suffixes of the languages, and only where the original exists.
- **Archives are not trusted.** No path from one reaches the file system: it is text for matching and display, and
  one that leads outside or is longer than 4 KiB is refused. Links are not followed, in archives or in the folder on the
  server, which is opened step by step without following any. An archive may hold 200,000 entries and unpack to 200 times
  its size (plus 1 GiB), the directory of a ZIP may take 64 MiB, its entries cannot share bytes, a stream ends where its
  entry said, and archives in archives stay closed. The work for a file does not grow with how many share its name,
  bytes or folder. ZIP64, Deflate64 and names in old encodings are read; an encrypted or damaged entry is reported and
  the rest comes in.
- **Jobs:** rows in a table with kind, typed payload, priority and attempts; the same work is queued
  once. Uploads come first, then the light versions of new videos, the backlog (the copies a leaving member keeps) and
  the light versions of older videos; work a client waits for moves up. A failed job is retried after 30 seconds, four times as long each
  time, and fails for good after five attempts. Jobs running at a crash or shutdown run again; a
  shutdown gives running jobs five seconds.
- **Nightly jobs** (snapshot, scrub, an import run of each Immich source unless one is waiting or running) are queued
  at backlog priority at `ELEA_NIGHTLY_AT` (03:00 by default) in the server's time zone. The database keeps the date
  of the last night queued: a server that was down at that time queues them once when it is back, not once per missed
  night, and a new server waits for its first night. A time a DST change skips runs at the same wall-clock time after
  the change; one that occurs twice runs at the first.
- **Snapshots** use SQLite's online backup from a connection of their own, in one read transaction (a consistent
  state that never holds up writers in WAL mode), 4 MiB per step with a short pause. The copy is written to a
  hidden temporary file in `<data>/snapshots/`, switched to rollback-journal mode so it is one self-contained file,
  `fsync`ed and renamed to `elea-<UTC time>.sqlite`. Only after that are snapshots beyond the newest 14 deleted. An
  admin can list them and make one at any time. The name of one made before going back ends in
  `-before-restore.sqlite`, so the mark is in every copy of the file and needs nothing in the database.
- **Restore:** `elea-server restore <snapshot>` takes the data directory's lock (`elea.lock`, which a running server
  holds too), so it runs only while no server does. The data directory may have no database or one without accounts
  and originals, as a fresh server leaves it; the originals come from the file backup. The snapshot is copied to a
  hidden temporary file, checked for integrity, refused when a newer server wrote it and migrated when an older one
  did. Then every original it refers to is read and compared by size and SHA-256. What is missing or damaged is listed
  and the copy deleted; only a complete restore replaces the database. A restored database is also checked against the
  secret key: API keys of Immich sources and secrets of sign-in providers it cannot open are listed as a warning, since
  an admin can enter them again. Sessions, devices, open invitations and album links of the snapshot end: the backup may
  be older than the moment somebody was locked out, and devices must ask again what the server has.
  `elea-server verify` runs both checks on the live database, beside a running server.
  In the browser the same code restores while the server runs (`/api/invitations/{token}/backup`), as long as nobody
  has an account and only for an open invitation of an admin. The checked copy then replaces the content of the database
  in one transaction instead of the file. Missing originals stop it unless the admin goes on without them.
- **Going back** (`/api/admin/snapshots/{name}/restore`, how far it is at `/api/admin/restore`) needs a fresh
  confirmation of who the admin is, and one runs at a time. The copy of the snapshot is checked and migrated as in a
  restore, a snapshot of the present is made, and then one write transaction with the copy attached changes the running
  database; a crash leaves the old or the new state, and no restart or maintenance mode is needed. The snapshot decides
  what the library holds and who is in the shared one, the present who may sign in and how the server is set up, so
  nobody who was locked out gets back in; a test fails for any table nobody decided about. The comparison names those
  who become members again or stop being ones. Edits come with their history, and presets come as they were, both with
  the tables of their looks. Albums come from the snapshot, but whom they are shared with and what those people added
  is as it is now, and a share ends where the album of then would show its member a photo they do not see in it today.
  Every share and link of a smart album ends, as the criteria of then may match anything. What guests sent waits as it
  does now, and whether guests may add is a setting of the present.
  Assets that are only in the present stay in the library of their contributor or the shared one and go into an album
  per contributor; those that were already deleted when the snapshot was made go to the trash. Assets none of whose
  files is left are left out, and the devices that sent them are revoked, so that they ask again. Every sync cursor
  from before is answered with `410 resync_required`: clients read everything anew and never trust what they knew to
  be stored.
- **Export:** `elea-server export --library <personal:username|shared> [--link] <target>` reads the database a page at
  a time beside a running server. Folders are `YYYY/MM` by local capture time, `undated` without one. Each file keeps
  its original name, made safe for every common file system (no path, control or reserved characters, no leading dot,
  no device names, at most 200 bytes); a second file of an asset with the same name gets its role after the stem, and
  an asset whose names are taken gets ` (n)` on all of them, so its files stay together. The sidecar `<file>.json`
  holds capture time with offset and source, caption, favourite, archive state, location, camera, contributor, the
  settings of an edit with its history, whether time and place were corrected, the names of the people in the photo,
  without where their faces are and without embeddings, and each file's role and SHA-256; the tables of imported looks
  the edits use are in `looks/<sha256>.cube`; the export of a personal library also names the albums that hold the
  asset, the owner's and those shared with them; the shared library belongs to several people, who do not know each
  other's albums, so its export names none. The full-size picture of an edit, light and colour included, is copied
  beside the original as `<stem>.edited.jpg` and named in the sidecar with its SHA-256; the sidecar says `pending` or
  `failed` instead when it is not drawn. The copy gets capture time with offset, position and camera as the library
  shows them, corrected ones included, and nothing else of the original; the server's own picture has none of it,
  since album links hand it out. Where they cannot be written the picture goes out without, and the sidecar says
  `metadataFailed`. A rerun replaces it when the edit or one of these changed and removes it with the edit, unless
  somebody changed the file. A manifest in the target makes reruns copy only what is new and move what changed month;
  the export never overwrites or deletes a file it did not write, and leaves the files of assets that left the library
  or went to the trash. `--link` hard-links instead of copying when the target is on the same file system and makes
  the originals read-only, since a linked file is the original.
- **Export in parts:** `POST /api/exports` prepares one library of the user in parts of 100 MB to 100 GB. Preparing
  writes down below `exports/` in the derived directory which files and sidecars each part holds; the parts are never
  stored, as that would take the space of the library a second time. Each is a stored ZIP put together from the
  originals while it is downloaded, always the same bytes, with a known length, a strong `ETag` and ranges, so a
  download that broke off goes on. An asset is never split, one larger than a part has its own, and each part lists
  the SHA-256 of its files below `checksums/`. The table of an imported look is in the first part with a photo that
  uses it; it is written down when preparing. The parts are the library at the moment of preparing: what arrives
  later is not in them, moves change nothing, and what the user no longer sees or the disk no longer has is left out,
  which changes the `ETag`. The pictures of edits stay too: an export has copies of them for as long as it is kept,
  with time, position and camera in them as above, so later edits change nothing. Their size counts when the free
  space is checked before preparing. One export per user and library is kept, for 30 days, and one prepared at a
  time. Only its user fetches it (`404` for others), at most 4 parts at a time, and a download ends when the session
  or device is signed out.
- **Download:** `POST /api/downloads` checks that the user sees every asset and keeps the list for 10 minutes under
  an id, at most 16 per user; `GET /api/downloads/{id}` streams a stored ZIP (ZIP64 where needed, CRC in data
  descriptors) with a known length, no copy on disk, at most 4 at a time per user. Each file is the original of the
  resource the asset shows, or the edited picture, named after the file the asset arrived with and the extension of
  the one it shows, made safe as in the export; names that clash regardless of case get ` (n)`. Assets the user no
  longer sees are left out, and the response breaks off when its session or device is signed out or the server stops.
- **Scrub:** a nightly job reads the originals read longest ago, never read ones first, up to a thirtieth of all
  bytes and at least 1 GiB, so each original is read about once a month. Per original it records when it was read,
  when its bytes last matched, and what is wrong: missing, wrong size, wrong hash or unreadable. Admins see the
  problems; the scrub never repairs, and a problem clears once the original reads intact again.
- **Disk space:** the server never fills a disk to the end, where SQLite and everything running would fail at once.
  Of the volume with the data it keeps a reserve free of 2 GiB and the size of the database, the room the journal and
  the nightly snapshot need. Work stops in an order: 3 GiB above the reserve the derived files wait (thumbnails,
  transcodes, models, search index, faces, text, map tiles), at the reserve uploads (`507 insufficient_storage`, before a
  byte is read when the length is known) and imports, while exports beside the data stop there too and a
  snapshot is still made as long as 1 GiB remains after it. Long work looks again every 64 MiB. Waiting jobs spend no
  attempt and go on by themselves within a minute of space being free. A derived directory on a volume of its own has
  its own 2 GiB and never stops an upload. A file system that does not tell its free space stops nothing.
  The storage page of administration shows how full the disks are and what the server's files take up, added up in
  the background and kept for ten minutes, since a large library has a million derived files.
- **Alerts** (`alerts` of `/api/me/notices`) tell people what needs their attention without a log: once when it
  begins, again only when it gets worse than what they were told, and gone when it is solved. The server looks every
  minute and writes only when something changed. Admins hear of a disk that fills up (until a tenth more than the
  threshold is free, so it does not come and go), of a nightly snapshot that failed or is missing for 48 hours (an hour
  after a start at the earliest, as a server that was off makes up for the night first), and of originals the scrub
  found missing or damaged, with more of them as news also after some were repaired. Each marks them as seen for
  themselves. There is no switch for them: what is solved goes, and a phone can be said to be no longer used.
- **Silent devices:** only its owner hears that a device stopped backing up, and only one that did regularly, on five
  days or more over at least two weeks. It is silent after three weeks without any request, which covers holidays, or
  after three times its usual pause between days with a backup when that is longer, so a tablet that backs up once a
  month may rest for three. A device counts as replaced, and nobody is told, when its owner backs up from another one
  of the same platform that signed in no more than a week before the old one's last request, or later. "No longer used"
  on the account page or in the alert ends it until the device backs up again; signing it out ends it for good. For
  this the server counts the days on which a device asked `POST /api/uploads/check` or sent
  `PUT /api/devices/current/backup`, by which apps report what is waiting, refused and left out. The account page shows
  it with each device; an older app is known by its checks alone.
- **Commands** are one tagged union on one endpoint. Each is validated, applied and recorded with a
  hash of its parsed content in one write transaction, which takes one sequence number for every row
  it changes; only rows whose value changes get it.
- **Tombstones** are rows of their own tables with sequence number and time: an asset that leaves a
  library records the library, a member who leaves the library, and dissolved stacks, deleted albums
  and assets taken out of an album their owner. Pruning those older than 90 days moves the sync
  horizon to the highest number it deleted.
- **Sync** reads each page from one snapshot. Per library, assets older than the user's membership
  come in id order at the membership's number, newer ones from the `(library, seq, id)` index.
- **Event streams** wake on every committed change and on every sign-out, then read the user's highest sequence number
  with the same queries sync uses, at most twice a second, and check that the stream's session or device is still live.
  A change to an invitation stores its sequence number on the invitee and on the library, a change to a group of
  suggested duplicates on its library, new contribution rules and changed album links on their user, a change to a
  shared album on its owner and members; a library's number counts for its members, and an asset in a shared album for
  everybody in it. That tells a member that something about such a photo changed, not what.
- **Shared albums:** `db/album_access.rs` alone decides who sees what in an album; every other query filters by
  library. A test walks all routes and commands of the OpenAPI document as a member and compares each answer about a
  photo of the album with the answer about one that does not exist; it fails for a route nobody decided about. The
  person who added an entry is a column of it, so leaving, disabling and moving need no bookkeeping.
- **Smart albums:** `albums.rule` holds the criteria as JSON, and `db/album_rules.rs` turns them into a view of the
  timeline each time, with the owner's eyes; no list of matches is stored that could go stale. `person_successors`
  records whom a merged person became. The counts and covers of the list of albums are kept in memory until the server's
  sequence number or the day changes. Any change to the owner's photos wakes the members of a smart album, one to
  people only when the rule names some: that tells them when, not what.
- **Purging** an asset, from the trash when its time is up or deleted for good, deletes its rows
  (resources, keys, album entries, what an import applied) and records its tombstone in one
  transaction, and queues its derived files and every original no resource needs any more. A job
  removes them, checking again in a write transaction that no blob row came back for an original,
  and an import checks that its original is still there in the transaction that uses it. A crash
  leaves at most a queued removal, never a row without its file. A job that writes derived files
  checks after writing, in a write transaction, that its asset still exists, and else queues their
  removal again, so files finished after a purge do not stay. An original goes a day after its
  last asset, so a file backup taken within a day of a database snapshot holds every original the
  snapshot refers to.
- **Files deleted for good** are remembered by hash, so that a second phone or a new sign-in does not bring them back:
  the upload check answers `deleted`, and the imports skip them. The record is kept per user, not per library,
  and belongs to who decided: who deleted the asset for good, or who put it in the trash until its time was up. In the
  shared library one member's deletion therefore never keeps another's phone from backing up its own copy. A file that
  any library the user sees still holds is found as before. Uploading a file by hand forgets it, and the account page
  forgets all of them at once. A hash says that somebody had a file, so nobody else is told, admins included. It stays
  as long as the account does, since a phone may keep a copy for years; leaving or dissolving the shared library
  changes nothing, as the decision was the user's own.
- **Duplicate finder:** a job after each derive, and hourly for the backlog, checks assets whose
  hash or library changed since their last check, 200 at a time. Two photos match within 4 of 64
  hash bits when both capture times from metadata agree (UTC when both know their offset, else the
  wall clock; to the millisecond when both have it), within 3 bits when either lacks one, never
  when the times differ. The times are those of the files, so a correction neither hides nor makes a
  match. Aspect ratios must agree within 2 %, the thumbhash colours on an 8 x 8 grid within 6 of 255
  on average, which keeps exposure brackets and colour edits apart; videos also by duration within
  200 ms. A group takes only assets that match every member, closest first, at most 12; an asset is
  in one open group. Groups are kept after a merge or dismissal, so those assets are not suggested
  together again. A merge that changes the capture time marks it fixed, so reading
  the files again does not undo it; a location it takes over is fixed the same way.
- **Corrections** are the columns of the asset with a flag each, `capture_fixed` and `location_fixed`; a fixed location
  that is empty is a removed one. Resources keep what the files say. Each correction is a command that remembers what
  it replaced per asset, so `undoCorrection` restores exactly that for as long as the command is kept. An asset
  corrected again since keeps the later correction; one in the trash is undone too, one the user no longer sees is left
  out. Times from 1800 to tomorrow and offsets of up to 14 hours are taken.
  The web app and the desktop app correct from the details, the context menu and the selection (T for the time, L for
  the location), show the first and last result before saving and offer the undo in their message. A stack's tile stands
  for all its assets.
- **Maintenance** is queued hourly at backlog priority: forgetting old commands, tombstones and
  seen notices, purging the trash, removing files, looking for duplicates, naming places and looking
  for the videos inside photos stored before and for what kind of photo those are.
- **Places:** the populated places of GeoNames (`cities500` with the regions of `admin1CodesASCII` and the German and
  English names of `alternateNamesV2`, CC BY 4.0, credited in the README and wherever clients list places) are embedded
  in the server, about 227,000 in a 5.5 MB file that `scripts/places-dataset.py` builds and that records the date of its
  download. Parts of a city and places that no longer exist are left out. A grid of 1° cells finds the nearest place to
  a position in 11 µs on average and takes about 7 MB of memory; nothing is fetched at run time. An asset more than 25
  km from every place, or without a position, has none. A job after each upload, merge and corrected location, and
  hourly for the backlog, looks up assets not yet checked, 200 at a time; a server with another version of the dataset
  checks every asset again. Places are rows of their own under their GeoNames id (city, region, ISO 3166 country code
  and position), and an asset refers to one. City and region are the dataset's names, and `de` beside them has the
  German ones where a place has others, which is about 2,700 places and 1,270 regions. Everybody gets both, and the
  client shows those of its language and names the country itself; what is stored, such as the rule of a smart album,
  names a place by its id. Towns in countries where the dataset lists German names of another time as current ones are
  shown with them only from 80,000 inhabitants. Sync carries an asset's place, album links never. `GET /api/places`
  lists the places of the timeline of a scope with count and cover, and the timeline filters by place. Each counts what
  the timeline shows of it: a personal copy steps back only for a shared one from the same place, and a stack across
  places counts at each. `GET /api/places/search` finds places of the dataset by how their German or English name
  begins, also a former one such as "Breslau", whatever its case and accents, the most populous first, then those of
  the regions of that name; a region or country code after a comma narrows them.
- **Map:** the web app's places open on a map, as the desktop app's do, with a switch to the grid that each browser
  remembers. Places are pinned at their own position, not at the photos'; places whose markers would overlap share one
  with the cover and count of the most photographed, and choosing it zooms in until they part. The view is kept in the
  address, so going into a place and back returns to it. The map is Leaflet (BSD-2-Clause), loaded only with the map.
  The browser never asks a stranger for tiles, which would tell them who looks at which areas:
  `GET /api/map/tiles/{z}/{x}/{y}` serves signed-in users and apps, album links never. The web app asks for them in its
  theme and language and with twice the pixels for a dense screen, and replaces them when the theme or the screen
  changes. Until they are there, the ground is the colour of the land on them; around the whole world it is that of the
  sea. A corner of the map names OpenMapTiles and OpenStreetMap when it opens and opens the credits in full with their
  links. Once the user moves or zooms the map, the names fold up into the icon beside them, as the attribution
  guidelines of the OpenStreetMap Foundation allow; they are back when the map opens again. A map that moves by itself,
  to fit what it shows, keeps the names.
- **Drawing the map:** the map is quiet, nearly without colour, so that the photos on it stand out: ground, water and
  woods, roads by class, borders and the names of places, those of streets only close by, no shops or sights. The server
  draws it with `crates/map`, light and dark (`theme`), with German or English names (`language`) and for dense screens
  with 512 px (`scale=2`); without parameters a tile is light, English and 256 px. The data are the vector tiles of
  OpenFreeMap in the schema of OpenMapTiles, © OpenMapTiles, © OpenStreetMap. OpenFreeMap is free, needs no key and
  allows caching. Beyond its last level, 14, the server draws the same data larger, up to 19.
  - *Why on the server:* all three apps show the same map with the code they have for pictures. MapLibre would be a
    heavy dependency with a renderer of its own in each of them. Finished quiet tiles are no way out: CARTO needs a key
    and forbids caching on a server, Stadia needs an account.
  - *Names* cross the edges of tiles, so each must come out the same on both sides. Which names win depends only on
    those that both vector tiles hold; a name whose fate depends on anything farther away is left out. Four tiles are
    drawn at once from one vector tile. Names of streets and rivers, which a vector tile holds only for itself, stay
    within it.
  - *Foreign data:* a vector tile is read by little code of our own, with limits on its size unpacked, its objects and
    points. A general protobuf decoder would first build all of it in memory, many times the size of the tile.
  - *Fetching:* once a day the server asks for the current edition of the tiles, about one a week. It fetches four at a
    time at most, with a User-Agent naming the app only. Vector tiles and pictures stay in the derived directory until a
    newer edition replaces them, at most 256 MiB, the least recently shown go first. While OpenFreeMap cannot be reached,
    old ones are served. At most half of the processors draw, four at most. OpenFreeMap is one constant, not
    configuration.
- **Memories:** the memories of a day are the earlier years in which assets were taken on that day of the same month,
  one memory per year, the latest first. The day of an asset is the local day of its capture time, as the timeline
  groups it, not the day in UTC. A memory holds what the library view of the timeline shows for its scope and in the
  same order: a stack counts once, on the day of the asset it is shown as, and trashed and archived assets are left
  out. Assets without a capture time are left out too, as the day they arrived says nothing about the day they were
  taken. In a common year the memories of 28 February also hold what was taken on 29 February, so those photos come up
  every year; in a leap year each of the two days has its own, and on 29 February only leap years have a memory.
  The cover is up to three assets, favourites first, then the newest. The client sends the day it is where the user
  is; the server never takes it from its own clock. `GET /api/memories` answers with year, count and cover,
  `GET /api/memories/{year}` with the assets in pages. Nothing is stored: each year is one range of the timeline's
  index, about 10 ms for a day in 25 years of 200,000 assets on a desktop computer.
  The web app shows today's memories in a row of cards above the newest photos, for the library chosen there, and none
  when there are none or they cannot be loaded. The timeline waits for their first answer, so nothing moves down; the
  day changes at midnight in an open tab. A memory opens on a page of its own, whose address names the day it is
  remembered on, so it stays the same after midnight.
  The Android and desktop apps compute them from their local store by the same rule and without the server, so they
  are there offline as well. On the phone, files it has not backed up yet belong to them by the date the timeline
  places them at.
- **Collections:** `db/collections.rs` turns each into one condition on an asset, which the timeline, the search and
  smart albums share, so nothing is stored that could go stale. `GET /api/collections` lists those of a scope that hold
  something with count and cover; `collection` narrows the timeline and the search. Counting them all takes about a
  second for 200,000 assets, so the answer is kept like the counts of smart albums. What only the files say is in the
  table `asset_traits`, written on arrival and kept through moves and copies:
  - **Selfies:** the lens is a "front camera" or "front TrueDepth camera", or Apple's `CameraType` is front. Samsung
    names no lens but adds a block to the end of the file.
  - **Panoramas:** Apple's `CustomRendered` 6, a `GPano` projection, Google's special type, `IsMergedPanorama` of
    Lightroom, and the panorama fields of Sony and Fujifilm. A wide picture alone is none.
  - **Screenshots:** Apple's comment says so. Elsewhere it is the name a system gives them, unless a camera is named.
  - **Photos from before** wait in `asset_traits_pending`. A job looks at 200 at a time, the newest first, goes on after
    a restart and lets other jobs go first. It reads the metadata stored with them and opens only files of Samsung.
- **What photos show:** a linear rule for each kind on the embedding that smart search has of a photo anyway, so no photo
  is looked at again and nothing more is downloaded. `scripts/contents/train.py` learns the rules from 11,725 photos
  that are free to use; its lists say where each is from and what it shows, and hold no photo. A threshold is as low as
  99 % precision on photos not taught with and a single mistake among everyday photos allow.
  - **Measured** on photos held out until the end: 211 of 235 documents are found, 50 of 50 receipts, 19 of 35 pages of
    handwriting and 77 of 89 illustrations, with three mistakes in about 3,000 photos, two of them receipts that count as
    receipts, and none in 2,000 everyday ones. The numbers for documents flatter: 199 of the 235 are from two sets of
    much alike papers taken with phones, and of the other 36 photos 18 are found. Missed are pages of magazines and books,
    certificates with pictures and papers seen from the side, and of handwriting cards, whiteboards and sheet music.
  - **Storage:** `photo_contents` holds what a rule found, `content_choices` what somebody said, and `asset_traits` what
    follows from both. A new rule or a new search model has a new name, so every photo is sorted again.
  - **The job** sorts 500 embeddings a run, after everything else. In a generated library of 200,000 photos it takes 24 s
    on a desktop processor for all of them, 0.14 s at most for one run. Meanwhile the timeline opens as fast as before, in
    0.18 s, and marking a favourite takes 6 ms at most.
- **QR codes** are read by `rxing` (Apache-2.0) in an `elea-ml` of its own, confined like the other and with less memory:
  it is code that works on what strangers put into a picture, and one that crashes it or keeps it busy interrupts no
  search. It gets previews of the server, refuses pictures above the size `elea-ml` takes, and has 30 s for one. A photo
  at which it fails twice while it can read another is left out. It needs no model and goes on without smart search. The
  reader looks at the full size and at half of it, 12 ms a photo on a desktop processor, and read 104 of 178 photos of QR
  codes from Wikimedia Commons. Bar codes are left out.
- **Smart search model:** SigLIP 2 ViT-B/16 at 224 px (Apache-2.0), whose text tower reads German as well as
  English, so a query needs no translation. `scripts/siglip2-model.py` exports both towers from pinned weights to
  ONNX and quantises them to int8, except the MLP output projections, which int8 breaks (cosine 0.85 against f32);
  the rest keeps a mean cosine above 0.99. The files, 590 MB, are release assets of the project, not part of the
  image: the server downloads them on first use from one fixed address (`ELEA_MODELS_URL` for a mirror), checks size
  and SHA-256 before it moves them into `<derived>/models`, and `elea-ml` checks the hash again before every load.
  `elea-server import-models` takes them from a directory instead. A file found damaged is downloaded again.
- **`elea-ml`** runs the models on ONNX Runtime, loaded at run time from `ORT_DYLIB_PATH` and pinned by SHA-256 in
  `scripts/onnxruntime.sh`, as a child process of the server, so its memory comes back and a crash leaves the server
  running. Calls and answers are JSON frames with a 32-bit length prefix over standard input and output. A process
  that stops, times out or answers something unreadable is killed and its open calls fail; the next call starts a
  new one after a pause that doubles from 0.5 s up to 5 minutes, and the admin page shows the last crash. The image
  tower is loaded while indexing and unloaded after a minute without work, the text tower on the first search and
  after five minutes; the process ends after ten. It takes about 350 MB while indexing, 1 GB with both towers.
  Microsoft's builds of ONNX Runtime send usage data to Microsoft unless `ORT_DISABLE_TELEMETRY` is 1: the server
  sets it, and `elea-ml` refuses to load the runtime without it. It only opens previews the server made itself, never a
  file as it came, and is confined all the same as the media tools are: it reads the derived files, writes nothing and
  has no network.
- **Face models:** InsightFace's `buffalo_l`, of which `elea-ml` runs the detector (SCRFD-10G) and the recogniser
  (ArcFace, ResNet-50, 512 values a face). They are licensed for non-commercial research only, so nothing is
  downloaded, looked for or stored until an admin turns faces on and accepts that licence in the same step. The
  archive comes from InsightFace's own release (289 MB, one constant, no mirror), checked by size and SHA-256, and
  `import-models` takes the archive or the two files. `ELEA_MODELS_URL` does not apply, as a mirror would publish them
  again. Turning faces off stops the work, and the people found so far stay; deleting what was found is a step of its
  own.
- **Finding faces:** a job looks at the 2048 px previews of photos the current model has not seen, the newest first,
  16 a run, after the search index has caught up, since `elea-ml` holds one image model at a time. Videos are left out:
  their poster frame seldom shows a face well. Every photo of a stack is looked at, but a person counts and shows a
  stack once. The detector sees a photo at 640 px, and again at 1280 px when the first look found a face below 80 px.
  Measured on 311 photos of public events from Wikimedia Commons with 1,450 faces, on four threads of a desktop
  processor: one look takes 0.15 s and finds 94 % of the faces from 40 px, both always 0.42 s and 99 %, the second
  only when needed 0.16 s in the median and 98 %. `elea-ml` takes half of the processors, at most four, and peaks at
  about 650 MB. Turned photos are upright in the preview; faces are aligned by their eyes, nose and mouth.
- **Grouping faces** works one face at a time, as photos keep arriving: density-based clustering made incremental. A
  new face joins a person, founds one with others nobody has, is suggested for one, or waits; a face that got a person
  makes the server look again at the waiting ones close to it. The comparison is brute force over int8 vectors with, for
  each person, up to 64 clear faces spread over time, so a child is known at every age. The thresholds, as cosines:
  - **0.42 to join**, as the mean of the three closest faces from different moments. Among 93 photos of one
    known person each, no pair of different people reached it (highest 0.406; 0.34 for one in a thousand).
  - **0.05 closer than the next person**, else a user decides: siblings and parents are alike.
  - **Three moments to found a person**, so a passer-by in a row of photos stays a stranger. A moment is a minute.
  - **0.32 to suggest** a face for a person, and 0.55 between the means of two people to ask whether they are one.
  - **50 px and a clarity of 18** (the length of the embedding before it is normalised) to speak for a person. Blurred
    faces are alike whoever they show: at 40 px and 14 a quarter of the people found were made of them.

  Of those 93 photos 84 % got into a group, all of them into the right one. The others are mostly profiles or years
  apart, and wait or are suggested. Children, whose faces change and are more alike, were not measured. In a library
  of 200,000 photos with 300,000 faces, grouping new ones takes 1.7 s and 240 MB, plus 15 ms for each face, on the
  same processor; by that, a first run needs about an hour to group all of them, beside the days of a small machine
  looking at the photos.
- **What users say** about people (names, hidden, cover, which face is whose or not whose, which two are not the same)
  is marked as theirs, lives in the database and so in every snapshot. A new model or a new rendering of a photo finds
  the faces again, matched to the known ones by where they are; what users said stays with them. Changes of people can
  be undone for 30 days, where nobody changed them again since. An admin can delete everything the models found, which
  turns faces off and keeps names and what users said; copies in old snapshots go as the snapshots do.
- **Faces marked by hand:** a user draws a frame around somebody the models missed: turned away, in sunglasses, too
  small. It is a face with a place and a person but without a vector, since the recogniser compares faces by eyes, nose
  and mouth, which such a frame may not show; so it never speaks for a person in the grouping. Its frame may be moved
  and resized, which a found face's may not. A place is in parts of the picture shown, lies within it and has sides of
  at least 0.5 %; a photo takes 100 frames, a video none, and no frame goes where a face is already (`place_taken`, as
  when two members mark the same person at once).
  - Faces are kept in parts of the file, so a frame drawn in an edited photo is mapped back through its edit: the centre
    turns with the photo and the size stays, so nothing grows or shrinks on the way there and back. In a straightened
    photo it may reach over the edge of the file and is cut there; one with less than a quarter of a side left is
    refused. A client sees only the part of a face the crop left. An edge it sends back as it got it keeps what is
    behind it, so moving another edge does not cut the face to the crop.
  - A later scan that finds the face within the frame makes the two one: the frame and what was said stay, the vector is
    new. It has to overlap by a half, or by a quarter when it is the only new face in the frame, as people draw around
    heads and the detector around faces.
  - "This is not a face" takes a statue or a pattern out of the faces and keeps its place, so neither a new scan nor a
    new model finds it there again. A drawn frame that no model found keeps nothing away.
  - Both survive like everything users said: a new model, a move to the other library and back, copies, merged
    duplicates and the deletion of what was found. Both can be undone.
  - All of it works while face recognition is off. Saying who is in a photo needs no model, no vector and no licence;
    it is a note a user writes, like a caption.
- **People API and sync:** `GET /api/people` lists the people of the libraries a user may see with a cover and a
  count, `/api/people/suggestions` what is unsure, and commands change them, so an app offline keeps them in its outbox.
  The sync carries people and the faces with a box and a person, without vectors, and tombstones for both; one
  tombstone empties the faces of a library. A client that starts to show people syncs from the start once. The
  timeline takes a person and the search up to ten, who all have to be in the photo. Album links never reach any of it.
- **Search index:** a job embeds the 512 px thumbnails of assets without an embedding of the current model, the
  newest first, 32 a run. The embeddings are stored as f16 in a table of their own, one row per asset; a row of
  another model counts as missing, so a new model indexes everything again. The server keeps an int8 copy with a
  scale per vector in memory (0.8 KB per asset, about 390 MB for 500,000) and takes in changes by sequence number. A
  search scans the copy of the libraries the user may see, with the filters applied, rescores the closest 1,000 from
  the f16 rows, drops those below a cosine of 0.05 and shows a stack by its best asset. 200,000 vectors scan in
  27 ms, and a search takes 1–2 ms once its text is embedded; the last 64 texts keep their embedding for paging.
- **Text models:** PP-OCRv6 by PaddlePaddle (Apache-2.0, code and weights): the tiny detector finds the lines and the
  small recogniser reads them, one for all languages in Latin letters, Chinese and Japanese. The three files, 23 MB, come
  unchanged from their publisher at Hugging Face, pinned by revision, size and SHA-256; `ELEA_MODELS_URL` and
  `import-models` work as for the search model. Text recognition is on by default: the download is small, the licence is
  free, nothing leaves the server, and only members of the library see the text. On 29 samples with 637 different words (receipts,
  letters, screenshots, slanted, turned and curved signs, a board in chalk, handwriting) it finds 90 % of the words.
  Bigger models of the family find no more; PP-OCRv5's for Latin letters finds 81 %. Legible handwriting comes to about
  half; old German handwriting and ornamental lettering are not read, and very long screenshots are too small in the
  preview. The recogniser knows neither the capital ẞ nor „ and ‚.
- **Reading text:** a job reads the 2048 px previews the current model has not read, the newest first, 16 a run, after
  the search index and the faces. The detector sees them at 1280 px. A line is laid flat along its middle, so curved
  ones are read, and read the other way up as well when it is doubtful. What is short and unsure is a pattern and no
  text. A photo is read for a minute at most and holds up to 400 lines and 20,000 characters; one `elea-ml` fails at twice,
  while it can read another, is left out, so none keeps the others waiting. On four threads of a desktop processor a
  photo without text takes 0.2 s and a page 0.75 s, and `elea-ml` peaks at 400 MB. From that an N100 needs 10 to 14 hours
  for 50,000 photos of which a fifth has text; this was not measured on one.
- **Stored text:** a row for each photo with its lines as JSON: text, confidence, the four corners in parts of the
  untouched file, where each word begins and ends, and whether the line stands beside the one before, such as a price. It
  goes when the photo is deleted for good, moves with it, is copied with it when a member leaves the shared library, and
  is in every snapshot; going back takes that of the snapshot, and what is missing is read again. The export leaves it
  out, since it can be made from the photo.
- **Full-text index:** SQLite's FTS5 over the words of every photo and video, one column each for the text in it, its
  caption, the names of its files and its cameras, folded by the server: case, accents and umlauts are gone, ß is ss,
  and digits are split at commas and points. A second column holds what belongs together: the groups of an IBAN or a phone
  number from each group on, words with signs in them and those broken at the end of a line. So `DE89370400440532013000`,
  `3704 0044`, `12.99`, `Kaese` and `Krankenversicherung` find what is written another way, as `IMG_1234`, `img1234` and
  `X-T5` do. Every word has to be there, wherever it is from; one of three letters or more also finds words that begin
  with it, but none is found from its middle. Triggers keep the index with the tables, whoever writes to them. In
  200,000 photos of which a fifth has 60 words in it, texts and index take 2 KB a photo. A word is found in 2 ms, a
  camera that took all of them in 1 s, and `IMG`, with which all their names begin, in 2 s.
- **Search API:** `POST /api/search` takes the text (1 to 300 characters), a scope and the timeline's filters
  (photos or videos, favourites, archive, people, place, first and last day) and pages the results. Photos with every
  word of it in their text, caption or file name come first, the newest before the others, then those that show it, then
  those with words that only begin like it or that have some of the words only in the name of their camera, as for
  `canon wedding`; when no photo has the whole words, these lead. Those found by their camera alone are last, since it
  may have taken most of the library. For the photos found by words the answer holds up to three rows of text, each with
  where it is from and split into what was found and what stands around it. When what photos show cannot be searched, the
  answer says why beside these photos; without any it is the error `search_disabled` while an admin has turned smart
  search off, which also stops downloads and indexing, `search_not_ready` until the model is in place or
  `search_unavailable` when it cannot run. `GET /api/search/progress` tells how many photos and videos of a scope have
  been looked at and in how many the text has been read, for as long as that goes on; a file that cannot be shown does not
  count. The web app says so beside the results until all but one in a hundred are read. While nothing is found it always
  does, and searches again as more is read. Album links never reach either. The web app searches from the header (`/` or
  Ctrl+K) and shows the results in the grid and viewer, with each filter above them as a control of its own; the desktop
  app sends its search to the server when signed in to one.
- **Text of a photo:** `GET /api/assets/{id}/text` answers with the lines and words at their place in the photo as edited,
  without the words the crop cut off, or in the untouched one with `original=true`, and marks the words `find` looks for as
  the search does. Only members of the library get it, `404` for everybody else. Album links and those an album is
  shared with get no text by any route: a crop may be there to hide it. Members find a photo by such words, since they
  can see the original as well.
- **Timeline:** months by local capture date, an asset without one by when it arrived. It leaves out the trash,
  the archive and assets still missing their primary resource. A stack shows as its key photo, or its earliest shown
  asset when the key is left out. In the combined view a personal asset is left out while the shared library shows
  an asset holding its primary file. The favourites outside the archive and the archive itself are views of the same
  timeline, with the same months and stacks.
  The library can also go by when assets were added, by month in UTC and the last first, to find what arrived just now.
  An import can put a whole library into one month, so the web app loads every month in parts of 2,000 assets (`offset`
  and `limit`), those in view, and lays out all of it from the bucket as ever. An index by arrival lets the server stop
  after the part. A change in the library has every loaded part read again, so parts from before and after it do not
  stay side by side. For a photo opened by its address, `GET /api/timeline/positions/{id}` tells the month and how many
  assets are listed before it.
- **Originals** are served as stored, with ranges, cached for good. Only photos, videos and audio
  keep their media type; anything else is plain bytes, and a sandboxing content security policy
  keeps a file from running as a page of the server.
- **The web app** is packed with gzip when it is built, not on every request: `<file>.gz` lies beside each file from
  2 KB on that gets smaller by it, and whoever takes gzip gets that one. The photos open with 0.7 MB that way instead of
  1.8 MB. Smaller files stay as they are, since a page of many is there sooner without unpacking each. Brotli would save
  another tenth, but browsers take it over HTTPS alone, and it would be a third copy of every file.
- **Perceptual hash:** a 64-bit DCT hash of a 32 x 32 greyscale rendering; time zones from GPS
  through an offline boundary dataset.
- **Media:** metadata is read with `exiftool -json -n -G1 -a`, and that object is the raw metadata
  kept per resource. A RAW is rendered from its largest embedded JPEG when that reaches the preview
  size, otherwise decoded: the camera's own rendering, in a fraction of the time and memory.
  Thumbhash and perceptual hash are computed from the thumbnail. A QuickTime `CreateDate`, which is
  UTC, keeps offset +00:00 when there is no position; a local time in a DST gap or fold takes the
  offset in force before the transition. Posters and transcodes tone-map HDR to SDR. Media jobs run
  (memory − 1.5 GB) / 768 MB at a time, at least one and at most one per processor.
- **Configuration:** environment variables (`ELEA_*`), listed in the README. Two directories: data
  (originals, database, snapshots) and derived files.
- **First admin and restore:** a fresh server prints nothing secret to its log. `elea-server
  invite-admin` prints an admin invitation link, which also offers to restore a backup, and `elea-server restore
  <snapshot>` restores into an empty data directory without a browser. Both run beside the image (`docker exec` or
  `docker run`), and the web app on a fresh server points to them.
- **Web sessions** are `HttpOnly`, `Secure` behind TLS, `SameSite=Lax` cookies; state-changing
  requests authenticated by a cookie must come from the server's own origin. A session ends after
  30 days without a request. Changing the password signs out the user's other web sessions, which
  cannot be listed one by one; devices stay signed in and are revoked individually. Disabling a user
  ends all their sessions and revokes their devices.
- **Sign-in throttle:** failed attempts are counted in memory per username and per client address
  (IPv6 per /64). After five attempts for a username, or twenty from an address, each further one
  waits twice as long as the last, up to 15 minutes. Behind a reverse proxy every client shares the
  proxy's address unless the proxy is listed in `ELEA_TRUSTED_PROXIES`.
- **Client address:** the peer's address, or, when the peer is a trusted proxy, the right-most address in
  `X-Forwarded-For` that is not itself trusted (the left-most when all are). A header with an entry that is not an
  address leaves the peer's. Without trusted proxies the header is ignored, so nobody can choose their address. The
  throttles and album links use this address; the server logs none.
- **Passkeys** use `webauthn-rs`. The relying party is the host of `ELEA_PUBLIC_URL`, which must be a domain
  behind HTTPS or localhost; otherwise passkeys are off and `/api/server` says so. Registration asks for user
  verification and, where the authenticator can make one, a discoverable credential, since sign-in names no user.
  Registrations start only from a confirmed session or device (see Confirmations). Challenges are
  single-use, valid for five minutes and kept in memory (at most 10,000 sign-ins and confirmations, the oldest giving
  way, and 1,000 registrations), so a restart only drops ceremonies in progress. Sign-in counts against the password throttle,
  per address and, once the passkey is known, per username. A disabled user's passkeys stay but are refused. The
  signature counter and backup flags are stored after each sign-in; a counter that did not increase is refused and
  logged as a possibly cloned authenticator. Changing the password keeps the passkeys, and deleting one keeps the
  sessions it started.
- **OIDC** is the authorization code flow with PKCE (S256), `state` and `nonce`, hand-written on
  `jsonwebtoken`, and needs `ELEA_PUBLIC_URL`: the redirect URI is `<ELEA_PUBLIC_URL>/api/auth/oidc/callback`.
  The provider must offer the code flow, S256 and a client secret by HTTP Basic or in the form; its
  discovery document and keys are read when it is added and again after an hour. A flow is kept in
  memory for ten minutes, used once (at most 1,000, the oldest giving way) and bound to the browser by
  an `HttpOnly` cookie on the callback path holding its `state`. Only the ID token is used, no
  userinfo, and no provider token is stored. It must be signed with an asymmetric algorithm by a key
  the provider publishes; an unknown key id reads the keys once more. `iss`, `aud` (with `azp` when
  there are several audiences), `exp`, `nbf`, `iat` and `nonce` are checked with a minute of leeway.
  The callback counts against the sign-in throttle per address and answers with a redirect: to the
  page the sign-in came from with a session like a password sign-in, or back to the sign-in, account
  or invitation page with an error code. A disabled user and an unknown identity get the same answer.
  The issuer of a provider cannot change, since subjects are unique only per issuer.
- **Confirmations:** the password at `POST /api/me/confirmation`, a passkey at
  `POST /api/me/confirmation/passkey`, or a flow at a connected provider with `prompt=login` and
  `max_age=0`, confirms the session or device for five minutes, kept in memory (at most 1,000). A
  passkey confirmation allows only the user's own passkeys, needs user verification, is finished by the
  session or device that started it, counts against the sign-in throttle per address and username, and
  signs nobody in. The provider's answer must name the identity linked to the account and come back
  to the session that started it, and an `auth_time` it sends must lie within the flow. A provider
  that ignores `prompt` and `max_age` and sends no `auth_time` can confirm with a sign-in it already
  had. Registering a passkey, setting a first password, linking an identity and allowing an app need a
  confirmation. A provider flow returns to the page of the web app that started it.
- **App sign-in:** `POST /api/auth/app-sign-ins` takes a loopback redirect URI (`http://127.0.0.1` or
  `http://[::1]` with a port, no `localhost`, no query), a `state`, an S256 challenge, the device name and
  platform, and answers with the page `/app-sign-in?request=<token>`. A request lives ten minutes in memory (at
  most 1,000) under the SHA-256 of its 32-byte token. Only a web session reads, allows or cancels it, never a
  device token, and allowing needs a confirmation within the last five minutes. Allowing ends the
  request and redirects with a code of 32 random bytes that works once within a minute; cancelling redirects
  with `error=access_denied`. `POST /api/auth/device/code` exchanges code and verifier for a device like a
  password sign-in, and refuses a disabled user; a wrong verifier spends the code. Unknown requests and codes
  count against the sign-in throttle per address. No web session is created for the app.
- **Album links:** a link's token is 32 random bytes in base64url, shown once and stored as its
  SHA-256 like a device token; the page is `/s/<token>` on `ELEA_PUBLIC_URL`, else on the web app's
  own origin. Visitors use `/api/public/links/<token>/…`, where every asset is checked against the
  album. A password is an Argon2id hash under the sign-in throttle, per link and per address;
  entering it sets a 12-hour `HttpOnly`, `SameSite=Strict` cookie limited to that link's routes, and
  a new password ends it. A token that opens nothing counts against the client's address like a
  failed sign-in, so tokens cannot be tried in bulk, while visits that work count nothing. Public
  answers carry `X-Robots-Tag: noindex` and `Referrer-Policy: no-referrer`, media `Cache-Control:
  private`. A download is named after the asset id with the original's extension.
- **Guests who add** (`/api/public/links/<token>/batches`) are the only ones without an account who write to the server:
  - Every request goes through the link again, password included, and one that sends bytes asks every 5 seconds whether
    the link still takes them.
  - A file may have 4 GiB. Of undecided files the server holds 5,000 or 100 GiB per link and 20,000 or 300 GiB in all.
    An address begins 60 batches and 3,000 files an hour and sends 24 at a time, all together 64. A request that is
    silent for a minute or slower than 1 KiB/s ends. The reserve of free disk space holds as for users.
  - The first bytes decide what a file is, never its name: JPEG, PNG, WebP, HEIC, AVIF, MP4, QuickTime and 3GP. RAW and
    everything else is turned away before any program opens it.
  - The media tools open such files one at a time, as one of the media jobs, with 2 GiB of address space, a time limit
    and no core dumps, vips without the loaders it calls untrusted, and ffmpeg only with the demuxer of MP4 and a list
    of codecs. Each file gets an exiftool of its own. What exiftool finds has to agree with the first bytes, with at
    most 210 megapixels.
  - Names of guests and files lose control and invisible characters and are only text.
  - Answers do not depend on what is in the library. The id of a batch is random and works only with its link.
  - The tools are confined as for every file (see "Confined tools" in this section). Not every kernel lets that
    through, and even where it does strangers use the server's time and disk, so an admin has to turn this on, and the
    switch says whether the tools are confined here.
- **Invitations** are valid for 7 days unless the admin picks 1 hour to 30 days, and work once.
  The web app offers 1, 7 and 30 days and shows the link only once.
- **Secrets** such as Immich API keys and OIDC client secrets are encrypted with XChaCha20-Poly1305 under a server key
  kept outside the data directory when configured, else in `secret.key` beside the database,
  created with mode 0600 when the first secret is stored. The record's id is the associated data,
  so a sealed key cannot be moved to another record.
- **Outgoing requests** to addresses an admin configured, such as an Immich server or an OIDC
  provider, resolve the
  host once, refuse it when any address is link-local (cloud metadata included), multicast,
  unspecified or reserved, and connect only to the checked addresses, so a second lookup cannot
  point elsewhere. Private and loopback addresses are allowed, since a household's Immich runs
  there. Plain HTTP only on the local network, no proxy, no redirects to another origin. An
  original from Immich may be up to 64 GiB.
- **Shared crates:** `crates/media` (`elea-media`, GPL-3.0) wraps the media tools and parses
  metadata, so a client can reuse it. `crates/immich` (`elea-immich`, GPL-3.0) is the read-only
  Immich client carried over from the desktop app.
- **OpenAPI:** generated from the Rust types with `utoipa`, served at `/api/openapi.json` and
  checked into `crates/protocol/openapi.json`; a test fails when the copy is stale. Every operation
  has its own id. The web app generates its TypeScript types from it (checked in, lint fails when
  stale) and does not decode answers at run time, since the server serves the app built from the
  same document.
- **Web app:** shadcn/ui on Base UI with its own tokens: neutral greys that never tint a photo,
  one blue accent, Fira Sans bundled. Theme (system, light, dark) and language are kept per browser,
  not per account, and can be changed before sign-in too. A route guard asks `/api/me`, sends a
  visitor without a session to sign-in and back to the page they wanted; a request that finds the
  session gone does the same.
- **Browser uploads:** three files at a time over XHR, the only browser API that reports upload
  progress. Files up to 64 MiB are hashed first, asked about with the upload check and sent in one
  request; larger ones skip the hash and go as a resumable upload in 16 MiB parts that survives a
  lost connection or a server restart.
- **Android store:** `apps/android/store` mirrors the library as the desktop does (see [Desktop
  app](desktop.md#sync)), in a database of its own per user, so nobody sees what another one had; signing out deletes
  it, being signed out by the server does not. It is plain SQL through the SQLite that `androidx.sqlite` bundles: a
  timeline of 100,000 assets is read into packed arrays, where Room would make an object per row, and the same SQLite
  runs in the tests and on every Android version. Assets have a key of the store's own, not only the server's id, so
  that photos that are only on the phone can join the timeline: the phone's files have keys below zero, and an asset
  that arrives with the content of one takes its key over. The app asks the media store what changed since its last
  look by its generation numbers, before Android 11 by going through all of it.
- **Android timeline and viewer:** one Compose canvas draws the grid, with the web's layout and a scroll and zoom
  state of its own: a dense level shows hundreds of tiles, too many for a node each. TalkBack gets nodes for the
  tiles on screen while it runs. Images are loaded by little code of our own instead of an image library, because the
  order matters: what is on screen first, files on the phone apart from requests, and nothing for photos that fly
  past. The viewer decodes the original once the preview's pixels run out, up to 100 MB in memory, beyond which it is
  sampled down. Video plays through Media3 with the device token, from the light version, and what the first answer
  gave stays the file of that player, as on the desktop; it begins with half a second in hand. The still stays until
  the first frame is drawn. When the phone fails to decode what it said it could, the app asks once more for H.264 and
  AAC. A photo with motion plays it while a finger holds it, and once from
  its badge or TalkBack's actions; nothing plays by itself. The motion fades in over the still, which stays where it
  is, and has no sound, since a finger on a photo must not stop the music. A clip inside a file of the phone is read in
  place. To share an original of the server it is first saved whole to a
  folder in the cache that is emptied after a day; a file of the phone is shared as it is.
- **Android stacks:** the store works out while it reads which photo a stack shows as, by the rule of the server and
  with the key photo picked on the phone, so stacks, month counts, places and memories are right offline. A move that
  still waits takes photos out of their stack at once: each library has its own stack of a burst. A swipe in the viewer
  goes from stack to stack, a strip above the actions through the photos of one. The photo on screen stays when the
  stack gets another key photo; when it goes away, the next one of its stack takes its place.
- **Android captions, RAW and trash:** a caption, the file a pair shows and a key photo wait in the queue and are laid
  over the assets when they are read. How many days the trash keeps things comes with every page of the sync.
- **Android albums beyond the sync:** what the server tells of shared and smart albums is in tables of its own, one row
  per entry, so a sync from the start leaves it alone and a photo of somebody else never is an asset. A row of a photo
  that is in the user's libraries only refers to it. Others get keys from 2^62 on, which no function for assets
  finds. Their pictures are in a directory apart from those of the libraries. An album is read in pages; an entry that
  was not in any of them goes once the last has arrived, so an attempt that breaks off removes nothing.
- **Android collections:** the store keeps what an asset is as bits, null for one that came from a server that did not
  tell. While there is such a row, the app asks the server after a sync whether it tells them and then begins a sync
  from the start. All collections are counted in one pass, which takes about 0.7 s for 200,000 assets in an emulator,
  where one timeline each takes two to three times as long; the last result shows until the next one is there.
- **Android corrections:** a correction waits in the queue with its parameters, and the queue is folded over the values
  of the server in order. The values shown are written into the assets, with those of the server beside them, so
  reading the timeline costs no more than without corrections. The undo of a change the server took keeps the value
  from before until the server has answered, unless the asset was corrected again. The offset of a photo is chosen
  among those in use, named by their zones at that time of the year.
- **Android contents:** what a photo shows is part of the same bits, with those of the server beside them and the queued
  corrections folded over. The update that brought them begins a sync from the start, whatever the server is: only it
  knows which photos were looked at before.
- **Android frames of faces:** the place shown is written into the face, with the server's beside it, as with corrections.
  A place counts only as long as the photo is turned and cropped as it was then, whatever becomes of its light: after
  that the queued frame is no longer laid over it, and the server refuses it. The tags are laid out in the layout phase
  from where the photo is, so they follow a zoom without composing anew.
- **Android edits:** a queued edit keeps the settings each photo has after it, with those the app does not know as they
  came. Where the server's picture is not the one wanted, the app works out the size, sets the server's size, hash and
  motion aside and marks the photo as drawn by the phone; the files are made when somebody looks at them, under a
  version of their own in the cache of images. The geometry in `core` runs against the same `edit-cases.json` as the
  server and the web, and what draws is one matrix for the editor and for the files.
- **Android albums:** changes to albums wait in the same queue as those to photos, sent in order, each under the id
  it was given on the phone. As the client gives an album its id, one made offline can be filled, renamed and deleted
  before the server knows it. The queue is laid over the albums when they are read, not written into them, so a
  refusal takes back only its own change; when the server refuses an album, what was queued for it goes with it, told
  once. Photos the server does not take into an album are left out and the rest is sent again. Links are made, listed
  and revoked online only, and the address of a new one is never written to the store.
- **Photos that are gone** or in the trash do not keep a change from the others: every client sends it again without
  those `assets_not_found` and `asset_trashed` name and says how many stayed as they were. To trash or delete what is
  gone already is done, without a word. Any other refusal is of the whole change.
- **Android shared library:** moving photos waits in the queue like every other change, so it shows at once and works
  offline. A move is all or none on the server, so one of what someone else added is undone as a whole. The store
  refuses what cannot work right away: moving back what someone else added, or anything in the trash. Creating,
  inviting, joining, leaving and the contribution rules need the server and say so while it cannot be reached.
  Invitations and notices live in memory only: they are fetched before the sync and shown after it, so a notice never
  points at photos the store does not have yet, and an answer asked for before the user changed something is dropped.
  Both count on the badge of the Library tab.
- **Android search:** the server searches; the app maps its ids to the assets of the store and shows them in the
  grid of the timeline, in the order of the server and without months. What the store does not have yet is counted
  above them and asks for a sync. The pages go by offset, so each begins with the last result of the one before: when
  another stands there, the library changed meanwhile and the app asks again from the start. The last 20 texts are
  kept in the store and go with it.
- **Android lock:** the question is Android's own `BiometricPrompt`, which our oldest version has, with the screen lock
  as the other way in; `androidx.biometric` would add a fragment for versions we do not support. On Android 10 that
  question reports a cancellation as soon as the user goes on to the PIN and nothing afterwards, so there the app asks
  with Android's older page for the screen lock, which takes the finger as well. It lies over the app, so leaving for up
  to five seconds while a question is up is not being away, nor is a turn of the screen. The pages leave the composition while it is locked and keep their state the
  way they do when the phone turns.
- **Android notification of memories:** off until the user turns it on. The phone finds the memories of the day in its
  store at the chosen time and asks nobody but, for five seconds, its own server for changes and the picture. It is an
  inexact alarm, which needs no permission, works in Doze and comes within the hour. The day counts as told before
  anything is looked up, and the last seven such days are kept, so neither a reboot nor a clock or time zone that is
  changed brings one twice; a day whose memories were opened in the app is silent. A locked screen shows it without
  photo and year where the user hides sensitive content. Signing out turns it off.
- **Android widget:** shows the memories of the day in turn, without any a favourite, another one each day, or else the
  latest photo. It is drawn anew when the day changes and when what it shows changed in the store; it does not poll, and
  nothing wakes the phone for it. It has at most six years, and all of its pictures together take two thirds of what
  Android allows a widget, so on a large one they are smaller. The latest year alone stays where the user removed
  animations or uses TalkBack. Signed out it says so without any picture. It is made of `RemoteViews`: Glance would
  bring WorkManager and DataStore along for two small layouts and has nothing that shows views in turn.
- **Android map:** the places come from the store, so the list works offline. The map is drawn by little code of our
  own: projection, gestures and markers around the image loader of the timeline, which gets the tiles from the server
  with the device token. A library would earn too little: the server draws the map already, MapLibre would add a native
  renderer of many megabytes, osmdroid is archived. Tiles are kept in the media cache and count towards its limit; after
  a day the app asks the server again and shows the old one while it cannot be reached. It asks for them light or dark
  and with German or English names, as the interface is, and at twice the scale, since the screens of phones are dense.
  The credits are a menu, whose rows are easier to hit than links in a text. Once the user moves the map, its names go
  and the (i) that opens them stays, as the attribution guidelines of OpenStreetMap allow.

## Layout

| Path | Content |
|---|---|
| `crates/protocol` | `elea-protocol`: API and sync types shared by the server and the Rust clients |
| `crates/server` | `elea-server`: HTTP, store, storage, uploads, sync, jobs, imports |
| `crates/map` | `elea-map`: draws the tiles of the map from vector tiles |
| `crates/color` | `elea-color`: what light and colour settings do to a pixel, looks and tables |
| `crates/ml` | `elea-ml`: runs the models of search, faces and text on ONNX Runtime in a process beside the server |
| `crates/ml-protocol` | `elea-ml-protocol`: the messages between the server and `elea-ml` |
| `crates/media` | `elea-media`: metadata, thumbnails and video through the media tools |
| `crates/immich` | `elea-immich`: read-only Immich API client |
| `crates/editing` | `elea-editing`: editing a photo without a store or a network, for every client in Rust |
| `crates/code-text` | `elea-code-text`: what the text of a QR code says and where it leads, for every client in Rust |
| `crates/library` | `elea-library`: the desktop app's local library (store, sync, media cache, changes, search) |
| `crates/bridge` | `elea-bridge`: C++ bindings of the local library for the desktop app (`cxx`) |
| `crates/android` | `elea-android`: what the Android app has Rust compute (JNI) |
| `apps/web` | Web app |
| `apps/linux` | Desktop app: Qt Quick and C++ on `crates/library` |
| `apps/android` | Android app: Kotlin and Compose |

`crates/server`, and `crates/map`, `crates/ml` and `crates/ml-protocol`, which only the server runs, are AGPL-3.0. The other
crates stay GPL-3.0 like the clients, so linking them does not put the clients under the AGPL.

## Stages

1. **Core** (done): users with invitations and passwords, devices, libraries and contribution rules,
   uploads, storage, metadata, thumbnails, sync, snapshots, restore and export, the nightly Immich
   import, the Docker image, and the desktop client on the new server. The Immich mobile apps keep
   backing up during this stage and the import carries their uploads across.
2. **Web app** (done): browsing and managing the library in the browser, album links for people without an
   account, passkeys, OIDC and the import from Google Photos and folders.
3. **Mobile apps:** iOS and Android, gallery and background upload (see Clients). From here on Immich is no
   longer needed for backups.
4. **Search and faces:** smart search with SigLIP 2 through ONNX Runtime, and places from an offline geocoding
   dataset, are done, as are memories in the web app, on Android and on the desktop. So are faces on the server and
   people in the web app, on Android and on the desktop, off unless an admin turns them on, and names on the photo in
   the web app, on Android and on the desktop. Text in photos is read on the server and shown in the web app, on
   Android and on the desktop. Faces in videos follow.
5. **Editing:** crop, light, colour, looks, presets and the history are done on the server, in the web app, on the
   desktop and on Android (see Editing).
