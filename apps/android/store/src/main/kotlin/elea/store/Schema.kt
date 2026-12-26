package elea.store

/**
 * The schema in steps; never change one that shipped, add another.
 *
 * Assets have a key of the store's own, which everything above the store uses, and so does each file on the phone. A
 * file the server gets hands its key to the asset, so whatever shows it notices nothing: keys of files are negative,
 * those of other assets positive. `asset_key` names the asset that has the file's content; a file without one is an
 * entry of the timeline. No asset has the key of a file but the one that file belongs to. `generation` tells the rows a
 * resync brought from those it left out. An album entry may arrive before its asset, so it refers to it by id only. Of
 * the fields a user changes, among them the library, assets keep what the server said (`server_…`) and what is shown:
 * that with the queued changes on top. Albums and their entries are only what the server said; whoever reads them puts
 * the changes on top, as they do for captions, the file shown and key photos of stacks. `raw` says whether an asset has
 * a file that shows as RAW, `trash_days` for how long the server keeps what is in the trash, null before it has told.
 * `time_read` says whether what only the file of a photo or video says was read.
 *
 * People are only what the server said, as albums are. Faces have both, `server_person_id` and `person_id`, and a key of
 * the store's own; like the entry of an album, one may arrive before its asset. A person belongs to a library, and to
 * their photos count only those in it. `change_faces` has whose each face is after a change; `photos_of` is the person
 * whose faces in its assets a change is about, null when it names the faces. `finds_faces` says whether the server looks
 * for faces, null before it has told.
 *
 * When and where an asset was taken is what is shown as well. While corrections of that are queued, `uncorrected` has
 * what the server said; few assets have any, so the others do not carry it twice. `restored` has what a queued undo
 * leads back to. `change_corrections` has what a correction says: `local` is the capture time to the nanosecond,
 * `seconds` how far to shift it or its offset from UTC, and the place of a position is there when the user chose it.
 *
 * Where a face is, is what is shown, too: `change_places` has where one is after a change, in the picture
 * `geometry_id`, and nothing for one that is gone; `unplaced` has what the server said meanwhile. A face only this phone
 * knows, which a user drew here, has the generation -1 until the server sends it; the sync does not say who else drew
 * which, so `drawn` tells it only of those. `edits` has the edits of photos: `settings` as the server wrote them, with
 * what this app does not know and with the style beside them as their `style`, and `rendered`, the settings of the
 * picture the server shows meanwhile, if known. `untouched_file` and `untouched_thumbhash` are the file of the photo and
 * the thumbhash of its picture from before the edit, by which the phone finds what it has of it.
 *
 * `presets` has one row at most, the list of the user's presets as the server sent it, and `look_tables` what the looks
 * among them and in edits are drawn with.
 *
 * `online_albums` is the list of all albums as the server told it last, also those the sync does not bring: smart ones
 * and those of others. `online_entries` has what is in one of these, and in one the user shares, as far as it was read:
 * `read_at` says when all of it was, `stale` that the list has told of changes since. Of an asset in a library of the
 * user (`in_library`) an entry says only what the album adds to it. Any other is seen through the album alone, under a
 * key that comes from its `number`, and must not outlive the entry on the phone. One that is not `listed` is there only as
 * the cover of its album. `added_by` is the name of who added it, null for the user. `added_place` says how many came
 * into the album after it, null as long as nobody wanted to know. `album_orders` is how this phone shows albums.
 *
 * `traits` says what an asset is besides, by the bits of [Trait], and is null as long as it came from a server that
 * did not know that. Users correct what photos show, so there is `server_traits`, too. `own_edit_at` is when the user last
 * made an edit that still counts. `tells_collections` says whether the server was found to know the traits, null before it
 * was asked, and `tells_contents` whether it has told what a photo shows.
 *
 * `german_places` has what places are called in German, by their id, as far as either name differs from that beside
 * `place_id`. It says nothing of any photo, so it keeps places no photo is from any more.
 */
internal val MIGRATIONS =
    listOf(
        """
        CREATE TABLE sync_state (
            cursor TEXT,
            generation INTEGER NOT NULL,
            resyncing INTEGER NOT NULL,
            complete INTEGER NOT NULL
        ) STRICT;
        INSERT INTO sync_state VALUES (NULL, 0, 0, 0);

        CREATE TABLE users (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            generation INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE libraries (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            name TEXT,
            generation INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE library_members (
            library_id TEXT NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
            position INTEGER NOT NULL,
            user_id TEXT NOT NULL,
            PRIMARY KEY (library_id, position)
        ) STRICT, WITHOUT ROWID;

        CREATE TABLE stacks (
            id TEXT PRIMARY KEY,
            library_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            key_asset_id TEXT NOT NULL,
            generation INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE assets (
            key INTEGER PRIMARY KEY,
            id TEXT NOT NULL UNIQUE,
            library_id TEXT NOT NULL,
            contributor_id TEXT NOT NULL,
            is_video INTEGER NOT NULL,
            taken_at INTEGER NOT NULL,
            offset_seconds INTEGER,
            capture_source TEXT,
            created_at INTEGER NOT NULL,
            width INTEGER,
            height INTEGER,
            duration_ms INTEGER,
            caption TEXT,
            display TEXT NOT NULL,
            thumbhash BLOB,
            stack_id TEXT,
            primary_resource_id TEXT NOT NULL,
            place_id INTEGER,
            city TEXT,
            region TEXT,
            country_code TEXT,
            latitude REAL,
            longitude REAL,
            server_favourite INTEGER NOT NULL,
            server_archived INTEGER NOT NULL,
            server_trashed INTEGER NOT NULL,
            favourite INTEGER NOT NULL DEFAULT 0,
            archived INTEGER NOT NULL DEFAULT 0,
            trashed INTEGER NOT NULL DEFAULT 0,
            trashed_at INTEGER,
            trashed_by TEXT,
            generation INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX assets_by_time ON assets (taken_at DESC, id DESC);
        CREATE INDEX assets_by_stack ON assets (stack_id) WHERE stack_id IS NOT NULL;

        CREATE TABLE resources (
            id TEXT PRIMARY KEY,
            asset_key INTEGER NOT NULL REFERENCES assets (key) ON DELETE CASCADE,
            role TEXT NOT NULL,
            sha256 BLOB NOT NULL,
            size INTEGER NOT NULL,
            camera_raw INTEGER NOT NULL,
            mime_type TEXT,
            original_filename TEXT,
            width INTEGER,
            height INTEGER
        ) STRICT;
        CREATE INDEX resources_by_asset ON resources (asset_key);
        CREATE INDEX resources_by_hash ON resources (sha256);

        CREATE TABLE albums (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            generation INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE album_assets (
            album_id TEXT NOT NULL,
            asset_id TEXT NOT NULL,
            added_at INTEGER NOT NULL,
            generation INTEGER NOT NULL,
            PRIMARY KEY (album_id, asset_id)
        ) STRICT, WITHOUT ROWID;
        CREATE INDEX album_assets_by_asset ON album_assets (asset_id);

        CREATE TABLE changes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            command_id TEXT NOT NULL,
            field TEXT NOT NULL,
            value INTEGER NOT NULL,
            sent_before_sync INTEGER
        ) STRICT;

        CREATE TABLE change_assets (
            asset_id TEXT NOT NULL,
            change_id INTEGER NOT NULL REFERENCES changes (id) ON DELETE CASCADE,
            PRIMARY KEY (asset_id, change_id)
        ) STRICT, WITHOUT ROWID;
        CREATE INDEX change_assets_by_change ON change_assets (change_id)
        """,
        """
        ALTER TABLE changes ADD COLUMN album_id TEXT;
        ALTER TABLE changes ADD COLUMN name TEXT;
        ALTER TABLE changes ADD COLUMN made_at INTEGER
        """,
        """
        CREATE TABLE searches (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            text TEXT NOT NULL UNIQUE COLLATE NOCASE
        ) STRICT
        """,
        """
        ALTER TABLE assets ADD COLUMN server_library_id TEXT NOT NULL DEFAULT '';
        UPDATE assets SET server_library_id = library_id
        """,
        """
        CREATE TABLE phone_volumes (
            name TEXT PRIMARY KEY,
            version TEXT NOT NULL,
            generation INTEGER,
            scope TEXT NOT NULL,
            mounted INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE phone_files (
            key INTEGER PRIMARY KEY,
            volume TEXT NOT NULL,
            media_id INTEGER NOT NULL,
            is_video INTEGER NOT NULL,
            mime_type TEXT,
            folder TEXT NOT NULL,
            name TEXT NOT NULL,
            stem TEXT NOT NULL,
            companion INTEGER NOT NULL,
            size INTEGER NOT NULL,
            modified INTEGER NOT NULL,
            media_taken INTEGER,
            generation INTEGER NOT NULL,
            width INTEGER,
            height INTEGER,
            duration_ms INTEGER,
            taken_at INTEGER NOT NULL,
            time_read INTEGER NOT NULL,
            sha256 BLOB,
            hashed_at INTEGER,
            asset_key INTEGER REFERENCES assets (key) ON DELETE SET NULL,
            UNIQUE (volume, media_id)
        ) STRICT;
        CREATE INDEX phone_files_by_time ON phone_files (taken_at DESC, key DESC);
        CREATE INDEX phone_files_unread ON phone_files (taken_at DESC) WHERE time_read = 0;
        CREATE INDEX phone_files_by_hash ON phone_files (sha256) WHERE sha256 IS NOT NULL;
        CREATE INDEX phone_files_by_asset ON phone_files (asset_key) WHERE asset_key IS NOT NULL;
        CREATE INDEX phone_files_by_size ON phone_files (size);
        CREATE INDEX phone_files_by_stem ON phone_files (stem, folder, volume);
        CREATE INDEX resources_by_size ON resources (size)
        """,
        // Which photos have motion comes with a resync and, for those on the phone, with reading them once more.
        """
        ALTER TABLE assets ADD COLUMN live INTEGER NOT NULL DEFAULT 0;
        UPDATE assets SET live = 1 WHERE is_video = 0
            AND key IN (SELECT asset_key FROM resources WHERE role IN ('pairedVideo', 'fullSizePairedVideo'));
        ALTER TABLE phone_files ADD COLUMN clip_offset INTEGER;
        ALTER TABLE phone_files ADD COLUMN clip_length INTEGER;
        UPDATE phone_files SET time_read = 0 WHERE is_video = 0;
        UPDATE sync_state SET cursor = NULL, resyncing = 1, generation = generation + 1 WHERE cursor IS NOT NULL
        """,
        """
        ALTER TABLE assets ADD COLUMN raw INTEGER NOT NULL DEFAULT 0;
        UPDATE assets SET raw = 1
            WHERE key IN (SELECT asset_key FROM resources WHERE camera_raw = 1 AND role IN ('photo', 'alternatePhoto'));
        ALTER TABLE sync_state ADD COLUMN trash_days INTEGER
        """,
        // Faces and people were skipped so far, so they come with a resync.
        """
        CREATE TABLE people (
            id TEXT PRIMARY KEY,
            library_id TEXT NOT NULL,
            name TEXT,
            hidden INTEGER NOT NULL,
            cover_face_id TEXT,
            generation INTEGER NOT NULL
        ) STRICT;

        CREATE TABLE faces (
            key INTEGER PRIMARY KEY,
            id TEXT NOT NULL UNIQUE,
            asset_id TEXT NOT NULL,
            server_person_id TEXT,
            person_id TEXT,
            "left" REAL NOT NULL,
            top REAL NOT NULL,
            width REAL NOT NULL,
            height REAL NOT NULL,
            generation INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX faces_by_asset ON faces (asset_id, person_id);
        CREATE INDEX faces_by_person ON faces (person_id, asset_id) WHERE person_id IS NOT NULL;

        CREATE TABLE change_faces (
            face_id TEXT NOT NULL,
            change_id INTEGER NOT NULL REFERENCES changes (id) ON DELETE CASCADE,
            person_id TEXT,
            PRIMARY KEY (face_id, change_id)
        ) STRICT, WITHOUT ROWID;
        CREATE INDEX change_faces_by_change ON change_faces (change_id);
        ALTER TABLE changes ADD COLUMN person_id TEXT;
        ALTER TABLE changes ADD COLUMN photos_of TEXT;
        CREATE INDEX changes_by_person ON changes (person_id) WHERE person_id IS NOT NULL;

        ALTER TABLE sync_state ADD COLUMN finds_faces INTEGER;
        UPDATE sync_state SET cursor = NULL, resyncing = 1, generation = generation + 1 WHERE cursor IS NOT NULL
        """,
        """
        CREATE TABLE change_corrections (
            change_id INTEGER PRIMARY KEY REFERENCES changes (id) ON DELETE CASCADE,
            local TEXT,
            seconds INTEGER,
            latitude REAL,
            longitude REAL,
            place_id INTEGER,
            city TEXT,
            region TEXT,
            country_code TEXT
        ) STRICT;

        CREATE TABLE uncorrected (
            asset_id TEXT PRIMARY KEY REFERENCES assets (id) ON DELETE CASCADE,
            taken_at INTEGER NOT NULL,
            offset_seconds INTEGER,
            capture_source TEXT,
            place_id INTEGER,
            city TEXT,
            region TEXT,
            country_code TEXT,
            latitude REAL,
            longitude REAL
        ) STRICT, WITHOUT ROWID;

        CREATE TABLE restored (
            change_id INTEGER NOT NULL REFERENCES changes (id) ON DELETE CASCADE,
            asset_id TEXT NOT NULL,
            taken_at INTEGER NOT NULL,
            offset_seconds INTEGER,
            capture_source TEXT,
            place_id INTEGER,
            city TEXT,
            region TEXT,
            country_code TEXT,
            latitude REAL,
            longitude REAL,
            PRIMARY KEY (change_id, asset_id)
        ) STRICT, WITHOUT ROWID
        """,
        // Edits were skipped so far, so they come with a resync.
        """
        ALTER TABLE faces ADD COLUMN drawn INTEGER NOT NULL DEFAULT 0;

        CREATE TABLE change_places (
            face_id TEXT NOT NULL,
            change_id INTEGER NOT NULL REFERENCES changes (id) ON DELETE CASCADE,
            geometry_id TEXT,
            "left" REAL,
            top REAL,
            width REAL,
            height REAL,
            PRIMARY KEY (face_id, change_id)
        ) STRICT, WITHOUT ROWID;
        CREATE INDEX change_places_by_change ON change_places (change_id);

        CREATE TABLE unplaced (
            face_id TEXT PRIMARY KEY,
            "left" REAL NOT NULL,
            top REAL NOT NULL,
            width REAL NOT NULL,
            height REAL NOT NULL
        ) STRICT, WITHOUT ROWID;

        CREATE TABLE edits (
            asset_id TEXT PRIMARY KEY REFERENCES assets (id) ON DELETE CASCADE,
            settings TEXT NOT NULL,
            state TEXT NOT NULL,
            rendering_id TEXT,
            geometry_id TEXT,
            rendered TEXT
        ) STRICT, WITHOUT ROWID;
        UPDATE sync_state SET cursor = NULL, resyncing = 1, generation = generation + 1 WHERE cursor IS NOT NULL
        """,
        """
        ALTER TABLE changes ADD COLUMN quarter_turns INTEGER;

        CREATE TABLE change_edits (
            asset_id TEXT NOT NULL,
            change_id INTEGER NOT NULL REFERENCES changes (id) ON DELETE CASCADE,
            settings TEXT,
            PRIMARY KEY (asset_id, change_id)
        ) STRICT, WITHOUT ROWID;
        CREATE INDEX change_edits_by_change ON change_edits (change_id);

        CREATE TABLE redrawn (
            asset_id TEXT PRIMARY KEY REFERENCES assets (id) ON DELETE CASCADE,
            width INTEGER,
            height INTEGER,
            thumbhash BLOB,
            live INTEGER NOT NULL,
            settings TEXT NOT NULL,
            of_file INTEGER NOT NULL
        ) STRICT, WITHOUT ROWID
        """,
        """
        CREATE TABLE online_albums (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            role TEXT NOT NULL,
            owner TEXT NOT NULL,
            members INTEGER NOT NULL,
            smart INTEGER NOT NULL,
            criteria_gone INTEGER NOT NULL,
            count INTEGER NOT NULL,
            cover_asset_id TEXT,
            cover_thumbhash BLOB,
            cover_in_library INTEGER NOT NULL,
            read_at INTEGER,
            stale INTEGER NOT NULL DEFAULT 0
        ) STRICT;

        CREATE TABLE online_entries (
            number INTEGER PRIMARY KEY AUTOINCREMENT,
            album_id TEXT NOT NULL REFERENCES online_albums (id) ON DELETE CASCADE,
            asset_id TEXT NOT NULL,
            listed INTEGER NOT NULL,
            in_library INTEGER NOT NULL,
            added_by TEXT,
            can_remove INTEGER NOT NULL DEFAULT 0,
            can_save INTEGER NOT NULL DEFAULT 0,
            is_video INTEGER NOT NULL DEFAULT 0,
            taken_at INTEGER NOT NULL DEFAULT 0,
            has_time INTEGER NOT NULL DEFAULT 0,
            width INTEGER,
            height INTEGER,
            duration_ms INTEGER,
            live INTEGER NOT NULL DEFAULT 0,
            thumbhash BLOB,
            UNIQUE (album_id, asset_id)
        ) STRICT;
        CREATE INDEX online_entries_by_asset ON online_entries (asset_id)
        """,
        """
        ALTER TABLE online_albums ADD COLUMN cover_chosen INTEGER NOT NULL DEFAULT 0;
        ALTER TABLE online_entries ADD COLUMN added_place INTEGER;

        CREATE TABLE album_orders (
            album_id TEXT PRIMARY KEY,
            shown_by TEXT NOT NULL
        ) STRICT, WITHOUT ROWID
        """,
        // The names were skipped so far, so they come with a resync.
        """
        CREATE TABLE german_places (
            id INTEGER PRIMARY KEY,
            city TEXT NOT NULL,
            region TEXT
        ) STRICT;
        UPDATE sync_state SET cursor = NULL, resyncing = 1, generation = generation + 1 WHERE cursor IS NOT NULL
        """,
        // Styles were skipped so far. An edit whose light and colour are those of the file can have one, too.
        """
        UPDATE sync_state SET cursor = NULL, resyncing = 1, generation = generation + 1
        WHERE cursor IS NOT NULL AND EXISTS (SELECT 1 FROM edits)
        """,
        """
        CREATE TABLE presets (list TEXT NOT NULL) STRICT;
        CREATE TABLE look_tables (sha256 TEXT PRIMARY KEY, content BLOB NOT NULL) STRICT
        """,
        // The steps that led to an edit, which go with it.
        "ALTER TABLE change_edits ADD COLUMN steps TEXT",
        // The look that is laid on photos, or the light and colour of another, as the server takes it.
        "ALTER TABLE changes ADD COLUMN style TEXT",
        """
        ALTER TABLE edits ADD COLUMN untouched_file TEXT;
        ALTER TABLE edits ADD COLUMN untouched_thumbhash BLOB
        """,
        // Both come with a resync, which begins once the server is known to tell them.
        """
        ALTER TABLE assets ADD COLUMN traits INTEGER;
        CREATE INDEX assets_untold ON assets (key) WHERE traits IS NULL;
        ALTER TABLE edits ADD COLUMN own_edit_at INTEGER;
        ALTER TABLE sync_state ADD COLUMN tells_collections INTEGER
        """,
        // What photos were recognised to show was skipped so far, so it comes with a resync.
        """
        ALTER TABLE assets ADD COLUMN server_traits INTEGER;
        UPDATE assets SET server_traits = traits;
        ALTER TABLE sync_state ADD COLUMN tells_contents INTEGER NOT NULL DEFAULT 0;
        UPDATE sync_state SET cursor = NULL, resyncing = 1, generation = generation + 1 WHERE cursor IS NOT NULL
        """,
        "CREATE TABLE pins (list TEXT NOT NULL) STRICT",
    )
