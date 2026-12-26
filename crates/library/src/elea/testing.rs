//! A real Elea server for tests: the `elea-server` binary of this workspace, started as a child process with its own
//! data directory. The server is AGPL, so it is run, never linked into this GPL crate.

use std::collections::HashMap;
use std::io::BufRead;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use elea_protocol::{
    AlbumAssets, AlbumMemberRole, AlbumMemberUpdate, AlbumName, AssetSummary, Command, CommandRequest,
    ContributionRule, ContributionRules, FittedStyles, LibraryKind, LinkAccess, Me, NoticePage, NoticeSettings,
    PresetImport, SharedLibraryInvitation, SmartAlbum, StylesToFit, SyncPage,
};
use reqwest::header::{CONTENT_TYPE, COOKIE, ORIGIN, SET_COOKIE};
use serde_json::{Value, json};
use uuid::Uuid;

use super::Client;
use crate::{Event, Library, Paths, Queue, Secrets};

pub(crate) const PASSWORD: &str = "a long enough password";

/// Builds the server binary once per test process and returns where it is.
fn binary() -> &'static Path {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY.get_or_init(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = std::process::Command::new(cargo)
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
            .args(["build", "--package", "elea-server", "--bin", "elea-server", "--message-format", "json"])
            .stderr(Stdio::inherit())
            .output()
            .expect("cargo runs");
        assert!(output.status.success(), "building elea-server failed");
        output
            .stdout
            .lines()
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
            .filter(|message| message["target"]["name"] == "elea-server")
            .find_map(|message| message["executable"].as_str().map(PathBuf::from))
            .expect("cargo names the elea-server executable")
    })
}

/// A signed-in web session of a user, for setting up what the tests need through the API. Its requests come from the
/// server's origin, as the web app's do.
#[derive(Debug, Clone)]
pub(crate) struct User {
    pub id: Uuid,
    pub username: String,
    cookie: String,
}

pub(crate) struct TestServer {
    pub url: String,
    directory: tempfile::TempDir,
    port: u16,
    child: Child,
    http: reqwest::Client,
    pub runtime: tokio::runtime::Runtime,
    admin: Option<User>,
}

impl TestServer {
    /// A fresh server with an admin, `anna`.
    pub fn start() -> Self {
        let directory = tempfile::tempdir().expect("temp dir");
        // A port found free may be taken by a server another test starts before this one binds it; then try another.
        let (port, child) = (0..5)
            .find_map(|_| {
                let port = TcpListener::bind("127.0.0.1:0").expect("free port").local_addr().expect("address").port();
                let mut child = spawn(directory.path(), port);
                listening(directory.path(), &mut child).then_some((port, child))
            })
            .expect("the server listens on a free port");
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("rt");
        let mut server = Self {
            url: format!("http://127.0.0.1:{port}"),
            directory,
            port,
            child,
            http: reqwest::Client::new(),
            runtime,
            admin: None,
        };
        let output = std::process::Command::new(binary())
            .arg("invite-admin")
            .envs(environment(server.directory.path(), port))
            .output()
            .expect("invite-admin runs");
        assert!(output.status.success(), "invite-admin failed");
        // The log goes to standard output as well, so the link is the line that starts with the server's address.
        let output = String::from_utf8(output.stdout).expect("text");
        let link = output.lines().find(|line| line.starts_with(&server.url)).expect("an invitation link");
        let token = link.trim().rsplit('/').next().expect("a token").to_owned();
        server.admin = Some(server.accept(&token, "anna"));
        server
    }

    pub fn admin(&self) -> &User {
        self.admin.as_ref().expect("the admin")
    }

    /// Another user, invited by the admin.
    pub fn add_user(&self, username: &str) -> User {
        let created =
            self.call(self.admin(), reqwest::Method::POST, "admin/invitations", Some(json!({ "admin": false })));
        let url = created["url"].as_str().expect("an invitation link").to_owned();
        self.accept(url.rsplit('/').next().expect("a token"), username)
    }

    /// Stops the server, as if it went away.
    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Starts the stopped server again at the same address, with the same data.
    pub fn restart(&mut self) {
        self.child = spawn(self.directory.path(), self.port);
        assert!(listening(self.directory.path(), &mut self.child), "the server listens on its port again");
    }

    /// Uploads a small JPEG that differs for each `seed` and returns its asset.
    pub fn upload(&self, user: &User, seed: u8) -> Uuid {
        self.upload_file(user, jpeg(seed), "photo", &format!("IMG_{seed:04}.jpg"), "image/jpeg", None)
    }

    /// Uploads a photo of a burst, whose id the camera wrote into its metadata, and returns its asset.
    pub fn upload_burst(&self, user: &User, seed: u8, burst_id: &str) -> Uuid {
        let bytes = tagged(seed, &[&format!("-XMP-GCamera:BurstID={burst_id}")]);
        self.upload_file(user, bytes, "photo", &format!("BURST_{seed:04}.jpg"), "image/jpeg", None)
    }

    /// Uploads a photo taken at `local`, such as `2024:05:01 12:34:56`, and returns its asset.
    pub fn upload_taken(&self, user: &User, seed: u8, local: &str) -> Uuid {
        let bytes = tagged(seed, &[&format!("-DateTimeOriginal={local}")]);
        self.upload_file(user, bytes, "photo", &format!("IMG_{seed:04}.jpg"), "image/jpeg", None)
    }

    /// Uploads a photo taken north and east of zero at `latitude`, `longitude` and returns its asset.
    pub fn upload_at(&self, user: &User, seed: u8, latitude: f64, longitude: f64) -> Uuid {
        let position = [
            format!("-GPSLatitude={latitude}"),
            "-GPSLatitudeRef=N".to_owned(),
            format!("-GPSLongitude={longitude}"),
            "-GPSLongitudeRef=E".to_owned(),
        ];
        let bytes = tagged(seed, &position.each_ref().map(String::as_str));
        self.upload_file(user, bytes, "photo", &format!("IMG_{seed:04}.jpg"), "image/jpeg", None)
    }

    /// Uploads a JPEG in `role` as a file of the asset the user's cloud library knows as `cloud_id`, and returns
    /// the asset.
    pub fn upload_to(&self, user: &User, seed: u8, role: &str, cloud_id: &str) -> Uuid {
        self.upload_file(user, jpeg(seed), role, &format!("IMG_{seed:04}.jpg"), "image/jpeg", Some(cloud_id))
    }

    /// Uploads a photo of 320 by 240 pixels whose quarters differ in colour and returns its asset, once the server has
    /// its thumbnail.
    pub fn upload_quarters(&self, user: &User) -> Uuid {
        self.upload_lighter_quarters(user, 0)
    }

    /// Another such photo, whose colours are `lighter`.
    pub fn upload_lighter_quarters(&self, user: &User, lighter: u8) -> Uuid {
        let colour = |x, y| match (x < 160, y < 120) {
            (true, true) => [200, 40, 40],
            (false, true) => [40, 160, 40],
            (true, false) => [40, 40, 200],
            (false, false) => [190, 190, 60],
        };
        let image = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb(colour(x, y).map(|part: u8| part + lighter)));
        let asset = self.upload_file(user, encoded(&image), "photo", "QUARTERS.jpg", "image/jpeg", None);
        self.wait_for_picture(user, asset);
        asset
    }

    /// Waits until the server tells of the thumbnail it made. One fetched before that counts as older and is fetched
    /// again, which fails without the server.
    pub fn wait_for_picture(&self, user: &User, id: Uuid) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while self.asset(user, id).is_none_or(|asset| asset.thumbhash.is_none()) {
            assert!(Instant::now() < deadline, "the server makes the thumbnail");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// What the server makes of the photo with each style.
    pub fn fitted(&self, user: &User, asset: Uuid, styles: &StylesToFit) -> FittedStyles {
        let body = serde_json::to_value(styles).expect("json");
        let fitted = self.call(user, reqwest::Method::POST, &format!("assets/{asset}/fitted"), Some(body));
        serde_json::from_value(fitted).expect("styles")
    }

    /// Imports the file of a look as a preset and returns its id.
    pub fn import_look(&self, user: &User, file: &str, look: &str) -> Uuid {
        let asked = self
            .request(user, reqwest::Method::POST, "presets/import", None)
            .header("elea-filename", file)
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(look.to_owned());
        self.runtime.block_on(async {
            let import: PresetImport = asked.send().await.expect("request").json().await.expect("an import");
            import.presets.first().expect("a preset").id
        })
    }

    pub fn delete_preset(&self, user: &User, id: Uuid) {
        self.call(user, reqwest::Method::POST, "presets/delete", Some(json!({ "presetIds": [id] })));
    }

    /// Uploads a second of H.264 video without sound and returns its asset.
    pub fn upload_video(&self, user: &User) -> Uuid {
        self.upload_file(user, video(), "video", "CLIP.mp4", "video/mp4", None)
    }

    /// Uploads a motion photo, a JPEG with an MP4 behind it, and returns its asset and the MP4.
    pub fn upload_motion_photo(&self, user: &User, seed: u8) -> (Uuid, Vec<u8>) {
        let clip = video();
        let offset = format!("-XMP-GCamera:MicroVideoOffset={}", clip.len());
        let bytes = [tagged(seed, &["-XMP-GCamera:MicroVideo=1", &offset]), clip.clone()].concat();
        (self.upload_file(user, bytes, "photo", &format!("MVIMG_{seed:04}.jpg"), "image/jpeg", None), clip)
    }

    fn upload_file(
        &self,
        user: &User,
        bytes: Vec<u8>,
        role: &str,
        name: &str,
        mime: &str,
        cloud_id: Option<&str>,
    ) -> Uuid {
        let response = self.runtime.block_on(async {
            let mut request = self
                .http
                .post(format!("{}/api/uploads", self.url))
                .header(COOKIE, &user.cookie)
                .header(ORIGIN, &self.url)
                .header("Elea-Resource-Role", role)
                .header("Elea-Filename", name)
                .header(CONTENT_TYPE, mime)
                .body(bytes);
            if let Some(cloud_id) = cloud_id {
                request = request.header("Elea-Cloud-Id", cloud_id);
            }
            let response = request.send().await.expect("upload");
            assert!(response.status().is_success(), "upload: {}", response.status());
            response.json::<Value>().await.expect("json")
        });
        response["assetId"].as_str().and_then(|id| Uuid::parse_str(id).ok()).expect("an asset id")
    }

    /// Has the server find people in the library of `user`, or the shared one: each with a name or none and a face in
    /// each of the assets. Returns the people. No event tells of it.
    pub fn find_people(&self, user: &User, shared: bool, people: &[(Option<&str>, &[Uuid])]) -> Vec<Uuid> {
        let kind = if shared { "shared" } else { "personal" };
        let libraries = self.call(user, reqwest::Method::GET, "libraries", None);
        let library = libraries.as_array().expect("libraries").iter().find(|library| library["kind"] == kind);
        let library = library.expect("the library")["id"].as_str().expect("an id").to_owned();
        let mut database = self.database();
        // At once, as the server does: a sync in between would not come back for the rest.
        let connection = database.transaction().expect("a transaction");
        let found: Vec<Uuid> = people
            .iter()
            .map(|(name, assets)| {
                let person = Uuid::now_v7();
                connection
                    .execute("UPDATE sequence SET value = value + 1", [])
                    .and_then(|_| {
                        connection.execute(
                            "INSERT INTO people (id, library_id, name, created_at, seq)
                             VALUES (?1, ?2, ?3, 0, (SELECT value FROM sequence))",
                            (person.to_string(), &library, name),
                        )
                    })
                    .expect("person");
                for asset in *assets {
                    let face = Uuid::now_v7().to_string();
                    connection
                        .execute(
                            r#"INSERT INTO faces (id, asset_id, library_id, "left", top, width, height, pixels, score,
                                clarity, model, person_id, pending, created_at, seq)
                             VALUES (?1, ?2, ?3, 0.1, 0.1, 0.5, 0.5, 100, 1, 1, 'test', ?4, 0, 0,
                                (SELECT value FROM sequence))"#,
                            (&face, asset.to_string(), &library, person.to_string()),
                        )
                        .expect("face");
                    connection
                        .execute("UPDATE people SET cover_face_id = ?1 WHERE id = ?2", (&face, person.to_string()))
                        .expect("cover");
                }
                person
            })
            .collect();
        connection.commit().expect("commit");
        found
    }

    /// Has the server ask whether the faces in `asset` nobody knows are `person`, and whether `person` is `other`.
    pub fn suggest(&self, person: Uuid, asset: Uuid, other: Uuid) {
        let (one, two) = (person.min(other).to_string(), person.max(other).to_string());
        let connection = self.database();
        connection
            .execute(
                "UPDATE faces SET suggested_person_id = ?1, person_id = NULL WHERE asset_id = ?2",
                (person.to_string(), asset.to_string()),
            )
            .and_then(|_| connection.execute("INSERT INTO people_alike VALUES (?1, ?2, 0.6)", (one, two)))
            .expect("suggestions");
    }

    /// Has the server find that the user's device of this name, which it signs in, stopped backing up; returns its id.
    /// The server looks again a minute after its start and takes the alert back.
    pub fn silence_device(&self, user: &User, name: &str) -> Uuid {
        let base = elea_immich::parse_server_address(&self.url).expect("address");
        let device =
            self.runtime.block_on(Client::create_device(&base, &user.username, PASSWORD, name)).expect("a device");
        let id = device.device_id;
        let connection = self.database();
        connection
            .execute(
                "INSERT INTO device_backups (device_id, first_at, last_at, active_days) VALUES (?1, 0, 0, 1)",
                [id.to_string()],
            )
            .and_then(|_| {
                connection.execute(
                    "INSERT INTO alerts (id, kind, subject, user_id, level, told_level, created_at)
                     SELECT ?1, 'silent_device', id, user_id, 1, 1, 1797760800 FROM devices WHERE id = ?2",
                    (Uuid::now_v7().to_string(), id.to_string()),
                )
            })
            .expect("an alert");
        id
    }

    /// Has the server find that the alert about the device was for nothing.
    pub fn solve_alerts(&self) {
        self.database().execute("DELETE FROM alerts", []).expect("solved");
    }

    fn database(&self) -> rusqlite::Connection {
        let connection = rusqlite::Connection::open(self.directory.path().join("data/elea.sqlite")).expect("database");
        connection.busy_timeout(Duration::from_secs(10)).expect("timeout");
        connection
    }

    /// Sends a command with a new id and returns the answer's status.
    pub fn command(&self, user: &User, command: Command) -> u16 {
        self.command_with_id(user, Uuid::now_v7(), command)
    }

    pub fn command_with_id(&self, user: &User, id: Uuid, command: Command) -> u16 {
        let body = serde_json::to_value(CommandRequest { id, command }).expect("json");
        self.status(user, reqwest::Method::POST, "commands", Some(body))
    }

    /// The asset as the user sees it now, from a sync from the start.
    pub fn asset(&self, user: &User, id: Uuid) -> Option<AssetSummary> {
        let mut after: Option<String> = None;
        loop {
            let path = match &after {
                Some(cursor) => format!("sync?after={cursor}"),
                None => "sync".to_owned(),
            };
            let page: SyncPage =
                serde_json::from_value(self.call(user, reqwest::Method::GET, &path, None)).expect("page");
            if let Some(asset) = page.assets.into_iter().find(|asset| asset.id == id) {
                return Some(asset);
            }
            if !page.has_more {
                return None;
            }
            after = Some(page.cursor);
        }
    }

    /// Creates the shared library with `owner` and has `members` join it.
    pub fn share(&self, owner: &User, members: &[&User]) -> elea_protocol::Library {
        let library: elea_protocol::Library = serde_json::from_value(self.call(
            owner,
            reqwest::Method::POST,
            "libraries/shared",
            Some(json!({ "name": "Family" })),
        ))
        .expect("library");
        for member in members {
            let invitation = self.invite(owner, member);
            self.answer_invitation(member, invitation, true);
        }
        assert_eq!(library.kind, LibraryKind::Shared);
        library
    }

    /// Creates an album of `user` that holds `assets`.
    pub fn album(&self, user: &User, name: &str, assets: &[Uuid]) -> Uuid {
        let album = Uuid::now_v7();
        assert_eq!(self.command(user, Command::CreateAlbum(AlbumName { album_id: album, name: name.to_owned() })), 200);
        if !assets.is_empty() {
            self.put_into_album(user, album, assets);
        }
        album
    }

    /// Creates an album of `user` that fills itself by `rule`, an `AlbumRule` as JSON.
    pub fn smart_album(&self, user: &User, name: &str, rule: &Value) -> Uuid {
        let album = Uuid::now_v7();
        let rule = serde_json::from_value(rule.clone()).expect("a rule");
        let smart = SmartAlbum { album_id: album, name: name.to_owned(), rule };
        assert_eq!(self.command(user, Command::CreateSmartAlbum(Box::new(smart))), 200);
        album
    }

    pub fn put_into_album(&self, user: &User, album: Uuid, assets: &[Uuid]) {
        let entries = AlbumAssets { album_id: album, asset_ids: assets.to_vec() };
        assert_eq!(self.command(user, Command::AddToAlbum(entries)), 200);
    }

    /// Has `owner` share their album with `user`, or change what `user` may do.
    pub fn share_album(&self, owner: &User, album: Uuid, user: &User, role: AlbumMemberRole) {
        let body = serde_json::to_value(AlbumMemberUpdate { role, accepts_future_photos: true }).expect("json");
        self.call(owner, reqwest::Method::PUT, &format!("albums/{album}/members/{}", user.id), Some(body));
    }

    pub fn allow_downloads(&self, owner: &User, album: Uuid, allowed: bool) {
        let body = json!({ "allowDownloads": allowed });
        self.call(owner, reqwest::Method::PUT, &format!("albums/{album}/sharing"), Some(body));
    }

    pub fn unshare_album(&self, owner: &User, album: Uuid, user: &User) {
        self.call(owner, reqwest::Method::DELETE, &format!("albums/{album}/members/{}", user.id), None);
    }

    /// Creates a link to an album of `owner` through which guests add photos, and lets them do so.
    pub fn guest_link(&self, owner: &User, album: Uuid, access: LinkAccess) {
        self.call(self.admin(), reqwest::Method::PATCH, "admin/guest-uploads", Some(json!({ "enabled": true })));
        self.call(owner, reqwest::Method::POST, &format!("albums/{album}/links"), Some(json!({ "access": access })));
    }

    /// The status with which a link answers a guest without a password.
    pub fn open_link(&self, address: &str) -> u16 {
        self.public_link(reqwest::Method::GET, address, "", None)
    }

    /// The status with which a link takes a password.
    pub fn unlock_link(&self, address: &str, password: &str) -> u16 {
        self.public_link(reqwest::Method::POST, address, "/unlock", Some(json!({ "password": password })))
    }

    fn public_link(&self, method: reqwest::Method, address: &str, action: &str, body: Option<Value>) -> u16 {
        let token = address.strip_prefix(&format!("{}/s/", self.url)).expect("a link to this server");
        let url = format!("{}/api/public/links/{token}{action}", self.url);
        let request = self.http.request(method, url);
        let request = if let Some(body) = body { request.json(&body) } else { request };
        self.runtime.block_on(async { request.send().await.expect("request").status().as_u16() })
    }

    /// Invites `user` into the shared library of `member`; nothing changes for them until they accept.
    pub fn invite(&self, member: &User, user: &User) -> Uuid {
        let body = json!({ "userId": user.id });
        let invitation: SharedLibraryInvitation = serde_json::from_value(self.call(
            member,
            reqwest::Method::POST,
            "libraries/shared/invitations",
            Some(body),
        ))
        .expect("invitation");
        invitation.id
    }

    pub fn answer_invitation(&self, user: &User, invitation: Uuid, accept: bool) {
        let answer = if accept { "accept" } else { "decline" };
        self.call(user, reqwest::Method::POST, &format!("libraries/shared/invitations/{invitation}/{answer}"), None);
    }

    pub fn contribution_rules(&self, user: &User) -> Vec<ContributionRule> {
        let answer = self.call(user, reqwest::Method::GET, "me/contribution-rules", None);
        serde_json::from_value::<ContributionRules>(answer).expect("rules").rules
    }

    /// Changes the user's rules as the web app does.
    pub fn set_contribution_rules(&self, user: &User, rules: Vec<ContributionRule>) {
        let body = serde_json::to_value(ContributionRules { rules }).expect("json");
        self.call(user, reqwest::Method::PUT, "me/contribution-rules", Some(body));
    }

    pub fn move_to(&self, user: &User, assets: &[Uuid], target: LibraryKind) {
        let body = json!({ "assetIds": assets, "target": target });
        assert_eq!(self.status(user, reqwest::Method::POST, "assets/move", Some(body)), 204);
    }

    /// The user's notices as the web app reads them.
    pub fn notices(&self, user: &User) -> NoticePage {
        serde_json::from_value(self.call(user, reqwest::Method::GET, "me/notices", None)).expect("notices")
    }

    /// Changes the user's notice settings as the web app does.
    pub fn set_notice_settings(&self, user: &User, settings: NoticeSettings) {
        let body = serde_json::to_value(settings).expect("json");
        self.call(user, reqwest::Method::PUT, "me/notice-settings", Some(body));
    }

    /// The names of the user's signed-in devices.
    pub fn devices(&self, user: &User) -> Vec<String> {
        let devices: Vec<elea_protocol::Device> =
            serde_json::from_value(self.call(user, reqwest::Method::GET, "devices", None)).expect("devices");
        devices.into_iter().map(|device| device.name).collect()
    }

    pub fn leave(&self, user: &User, keep: elea_protocol::LeaveKeep) {
        let body = serde_json::to_value(elea_protocol::SharedLibraryLeave { keep }).expect("json");
        self.call(user, reqwest::Method::POST, "libraries/shared/leave", Some(body));
    }

    /// Signs out every device of the user, as another client of theirs can.
    pub fn revoke_devices(&self, user: &User) {
        let devices = self.call(user, reqwest::Method::GET, "devices", None);
        for device in devices.as_array().expect("devices") {
            let path = format!("devices/{}", device["id"].as_str().expect("id"));
            assert_eq!(self.status(user, reqwest::Method::DELETE, &path, None), 204);
        }
    }

    /// Plays the browser of a sign-in through it: `user` confirms with the password and approves the app on `page`.
    /// Returns where the server sends the browser next.
    pub fn approve_app_sign_in(&self, user: &User, page: &str) -> String {
        self.call(user, reqwest::Method::POST, "me/confirmation", Some(json!({ "password": PASSWORD })));
        let path = format!("auth/app-sign-ins/{}/approval", app_sign_in_request(page));
        self.call(user, reqwest::Method::POST, &path, None)["url"].as_str().expect("the app's address").to_owned()
    }

    /// Like [`TestServer::approve_app_sign_in`], but `user` cancels.
    pub fn cancel_app_sign_in(&self, user: &User, page: &str) -> String {
        let path = format!("auth/app-sign-ins/{}", app_sign_in_request(page));
        self.call(user, reqwest::Method::DELETE, &path, None)["url"].as_str().expect("the app's address").to_owned()
    }

    /// Opens `url` in the browser the tests play: the status and the page.
    pub fn browse(&self, url: &str) -> (u16, String) {
        self.try_browse(url).expect("an answer")
    }

    /// Like [`TestServer::browse`], but `None` when nothing answers.
    pub fn try_browse(&self, url: &str) -> Option<(u16, String)> {
        self.runtime.block_on(async {
            let response = self.http.get(url).send().await.ok()?;
            Some((response.status().as_u16(), response.text().await.expect("a page")))
        })
    }

    fn accept(&self, token: &str, username: &str) -> User {
        let body = json!({ "username": username, "name": username.to_uppercase(), "password": PASSWORD });
        self.runtime.block_on(async {
            let response = self
                .http
                .post(format!("{}/api/invitations/{token}/accept", self.url))
                .json(&body)
                .send()
                .await
                .expect("accept");
            assert_eq!(response.status(), 201, "accepting the invitation");
            let cookie = response
                .headers()
                .get(SET_COOKIE)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(';').next())
                .expect("a session cookie")
                .to_owned();
            let me: Me = response.json().await.expect("me");
            User { id: me.id, username: me.username, cookie }
        })
    }

    pub fn call(&self, user: &User, method: reqwest::Method, path: &str, body: Option<Value>) -> Value {
        self.runtime.block_on(async {
            let response = self.request(user, method, path, body).send().await.expect("request");
            let status = response.status();
            let text = response.text().await.expect("body");
            assert!(status.is_success(), "{path}: {status} {text}");
            if text.is_empty() { Value::Null } else { serde_json::from_str(&text).expect("json") }
        })
    }

    fn status(&self, user: &User, method: reqwest::Method, path: &str, body: Option<Value>) -> u16 {
        self.runtime
            .block_on(async { self.request(user, method, path, body).send().await.expect("request").status().as_u16() })
    }

    fn request(
        &self,
        user: &User,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> reqwest::RequestBuilder {
        let request = self
            .http
            .request(method, format!("{}/api/{path}", self.url))
            .header(COOKIE, &user.cookie)
            .header(ORIGIN, &self.url);
        match body {
            Some(body) => request.json(&body),
            None => request,
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A small JPEG whose colour follows `seed`: red grows with it, blue shrinks.
/// The JPEG of `seed` with the metadata exiftool writes for `tags`.
fn tagged(seed: u8, tags: &[&str]) -> Vec<u8> {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("photo.jpg");
    std::fs::write(&path, jpeg(seed)).expect("write");
    let status = std::process::Command::new("exiftool")
        .args(["-q", "-overwrite_original"])
        .args(tags)
        .arg(&path)
        .status()
        .expect("exiftool runs");
    assert!(status.success(), "exiftool failed");
    std::fs::read(&path).expect("the photo")
}

/// A second of video from ffmpeg, which the server needs as well.
fn video() -> Vec<u8> {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("clip.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=1:size=64x48:rate=10"])
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart"])
        .arg(&path)
        .status()
        .expect("ffmpeg runs");
    assert!(status.success(), "ffmpeg failed");
    std::fs::read(&path).expect("the clip")
}

fn jpeg(seed: u8) -> Vec<u8> {
    let pixels: Vec<u8> = (0..16 * 16).flat_map(|i: u32| [seed, i.to_le_bytes()[0], 255 - seed]).collect();
    encoded(&image::RgbImage::from_raw(16, 16, pixels).expect("pixels"))
}

fn encoded(image: &image::RgbImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Jpeg).expect("encode");
    bytes
}

/// The `request` of the URL of the page that signs an app in.
fn app_sign_in_request(page: &str) -> String {
    let url = reqwest::Url::parse(page).expect("a URL");
    assert_eq!(url.path(), "/app-sign-in");
    url.query_pairs().find(|(name, _)| name == "request").expect("a request").1.into_owned()
}

fn environment(directory: &Path, port: u16) -> Vec<(&'static str, String)> {
    vec![
        ("ELEA_DATA_DIR", directory.join("data").display().to_string()),
        ("ELEA_DERIVED_DIR", directory.join("derived").display().to_string()),
        ("ELEA_ADDR", format!("127.0.0.1:{port}")),
        ("ELEA_PUBLIC_URL", format!("http://127.0.0.1:{port}")),
        ("RUST_LOG", "warn,elea_server=info".to_owned()),
        // Nothing listens there, so smart search stays without its model instead of downloading it.
        ("ELEA_MODELS_URL", "http://127.0.0.1:9/".to_owned()),
    ]
}

fn spawn(directory: &Path, port: u16) -> Child {
    let log = std::fs::File::create(directory.join("server.log")).expect("log file");
    std::process::Command::new(binary())
        .envs(environment(directory, port))
        .stdout(log.try_clone().expect("log file"))
        .stderr(log)
        .spawn()
        .expect("the server starts")
}

/// Waits until `child` itself listens, not a server of another test that holds the port; `false` when it exited.
fn listening(directory: &Path, child: &mut Child) -> bool {
    let log = directory.join("server.log");
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        if std::fs::read_to_string(&log).is_ok_and(|text| text.contains("listening app=")) {
            return true;
        }
        if child.try_wait().expect("the server's state").is_some() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the server did not come up");
}

/// Keeps secrets in memory, so no test reaches the user's keyring.
#[derive(Debug, Default, Clone)]
pub(crate) struct MemorySecrets(pub Arc<Mutex<HashMap<String, String>>>);

impl Secrets for MemorySecrets {
    fn load(&self, account: &str) -> crate::Result<Option<String>> {
        Ok(self.0.lock().expect("lock").get(account).cloned())
    }
    fn save(&self, account: &str, secret: &str) -> crate::Result<()> {
        self.0.lock().expect("lock").insert(account.to_owned(), secret.to_owned());
        Ok(())
    }
    fn delete(&self, account: &str) -> crate::Result<()> {
        self.0.lock().expect("lock").remove(account);
        Ok(())
    }
}

pub(crate) fn paths(directory: &tempfile::TempDir) -> Paths {
    Paths { data: directory.path().join("data"), cache: directory.path().join("cache") }
}

pub(crate) fn open(paths: &Paths, secrets: &MemorySecrets) -> (Library, Receiver<Event>) {
    let (sender, receiver) = channel();
    let sender = Mutex::new(sender);
    let library = Library::open(
        paths.clone(),
        Box::new(secrets.clone()),
        Box::new(move |event| {
            let _ = sender.lock().expect("lock").send(event);
        }),
    )
    .expect("open");
    (library, receiver)
}

pub(crate) fn wait_for(events: &Receiver<Event>, wanted: impl Fn(&Event) -> bool) -> Event {
    loop {
        let event = events.recv_timeout(Duration::from_secs(20)).expect("an event in time");
        if wanted(&event) {
            return event;
        }
    }
}

/// Waits until `check` holds, looking again after each event.
pub(crate) fn wait_until(events: &Receiver<Event>, check: impl Fn() -> bool) {
    while !check() {
        wait_for(events, |_| true);
    }
}

pub(crate) fn queue(library: &Library) -> Queue {
    library.queue().expect("queue")
}
