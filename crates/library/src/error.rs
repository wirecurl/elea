/// Everything that can go wrong in the library.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Server(#[from] elea_immich::Error),
    #[error(transparent)]
    Elea(#[from] crate::elea::Error),
    #[error("the local store failed: {0}")]
    Store(#[from] rusqlite::Error),
    #[error("a file could not be read or written: {0}")]
    Io(#[from] std::io::Error),
    #[error("the image could not be decoded: {0}")]
    Decode(String),
    #[error("no account is signed in")]
    SignedOut,
    #[error("the system keyring failed: {0}")]
    Keyring(String),
    #[error("the asset is not in the library")]
    UnknownAsset,
    #[error("the asset is not in the album")]
    NotInAlbum,
    #[error("some of the assets cannot be moved there")]
    Unmovable,
    #[error("the asset is in the trash")]
    Trashed,
    #[error("only photos can be edited")]
    NotAPhoto,
    #[error("a later version edited the photo")]
    LaterEdit,
    #[error("the user is not in a shared library")]
    NotMember,
    #[error("the user is not on the server any more")]
    UnknownUser,
    #[error("the link is not there any more")]
    UnknownLink,
    #[error("the invitation is not open any more")]
    UnknownInvitation,
    #[error("the day is out of range")]
    InvalidDay,
    #[error("the time is out of range")]
    InvalidMoment,
    #[error("the correction cannot be undone any more")]
    UnknownCorrection,
    #[error("the notice is not there any more")]
    UnknownNotice,
    #[error("the picture is not kept on this computer")]
    NotKept,
    #[error("the server has yet to say which place this is")]
    UnknownPlace,
    #[error("the user has no profile picture")]
    NoPicture,
    #[error("the face is not there any more")]
    UnknownFace,
    #[error("the photo shows another picture than the place of the face is in")]
    PictureChanged,
    #[error("the photo has a face at this place")]
    PlaceTaken,
    #[error("the server does not offer this")]
    Unsupported,
    #[error("the sign-in was cancelled")]
    SignInCancelled,
    #[error("the browser did not bring the sign-in back in time")]
    SignInTimedOut,
}

impl From<elea_editing::SizeMismatch> for Error {
    fn from(error: elea_editing::SizeMismatch) -> Self {
        Self::Decode(error.to_string())
    }
}

/// What the user is told about an [`Error`]; the message adds the details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The server could not be reached or is struggling; trying again later can help.
    Offline,
    InvalidAddress,
    /// The server rejected the key, or the key lacks a permission.
    Unauthorized,
    /// The server signed this install out; signing in again continues with the local copy.
    SignedOut,
    UnsupportedServer,
    /// The account is read-only and nothing was sent.
    ReadOnly,
    Keyring,
    /// The username or the password is wrong.
    InvalidCredentials,
    /// Too many failed sign-ins; the server waits before it takes another.
    TooManyAttempts,
    /// The server's certificate is not trusted, or the connection is no TLS.
    Tls,
    /// What answers at the address is not an Elea server.
    AnotherServer,
    /// The assets no longer exist, or the user no longer sees them.
    AssetsGone,
    /// Someone moved the asset to the trash, which wins over edits.
    AssetTrashed,
    /// The asset is in no stack any more, so none can show as it.
    NotStacked,
    /// Only who added an asset to the shared library may delete it for good.
    NotContributor,
    /// Some assets cannot move to the other library: they are in the trash, gone, or someone else added them.
    Unmovable,
    /// Only photos can be turned and cropped, no videos.
    NotAPhoto,
    /// The photo was edited with settings only a later version knows.
    LaterEdit,
    /// The settings of an edit do not fit the photo.
    InvalidEdit,
    /// The user has as many presets as there may be.
    TooManyPresets,
    /// The user has as many pins as there may be.
    TooManyPins,
    /// The user is not in a shared library, or not any more.
    NotMember,
    /// The server has a shared library, which the user is not in; there is at most one.
    SharedLibraryExists,
    AlreadyMember,
    AlreadyInvited,
    /// The user to invite has no account on the server any more.
    UnknownUser,
    /// The invitation was answered or its library is gone.
    InvitationGone,
    /// The person was merged with someone or has no faces left.
    PersonGone,
    /// The faces are gone or show someone else.
    FacesGone,
    /// The photo was turned or cropped since the frame of a face was put on it.
    PictureChanged,
    /// The photo was edited elsewhere meanwhile, so the edit made here was not taken.
    EditOutdated,
    /// The photo has a face where another was put, as when two members mark the same one.
    PlaceTaken,
    /// Users drew as many frames in the photo as it takes.
    TooManyFaces,
    /// Only frames users drew can be moved, and this one is the server's.
    FaceNotDrawn,
    /// People and faces of two libraries do not mix.
    AnotherLibrary,
    /// What was to be undone is too old or gone.
    UndoGone,
    /// The album was deleted, or is no longer shared with the user.
    AlbumGone,
    /// Only the owner of an album may do this, or somebody who may add to it.
    AlbumForbidden,
    /// Only who added something to an album or whose album it is takes it out.
    AlbumEntryForbidden,
    /// The album fills itself.
    SmartAlbum,
    /// The album is not shared with this person any more.
    NotAlbumMember,
    /// The criteria of the album leave something out, which others could tell from what it shows.
    AlbumNotShareable,
    /// The link to an album was revoked.
    LinkGone,
    /// The last day of a link is over.
    LinkExpiryPast,
    /// Others see the album and would see whatever its new criteria match, which the user has to accept.
    FuturePhotosNotAccepted,
    /// A person, place or album among the criteria is gone, or out of the user's sight.
    CriteriaGone,
    /// What was to be the cover of an album is not in it any more.
    NotInAlbum,
    /// The album does not allow downloads of what others added.
    DownloadsForbidden,
    /// A capture time is from 1800 to tomorrow.
    ImplausibleTime,
    /// Some of the assets have no capture time to change.
    NoCaptureTime,
    /// The server does not offer this.
    Unsupported,
    /// The sign-in through the browser was cancelled there or in the app.
    Cancelled,
    /// The browser did not bring the sign-in back in time.
    TimedOut,
    /// The server's smart search is turned off, still getting its model ready, or cannot run it.
    SearchUnavailable,
    Other,
}

impl Error {
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        use crate::elea::{Error as Elea, code};
        match self {
            Self::Server(elea_immich::Error::Network(error)) | Self::Elea(Elea::Network(error)) if is_tls(error) => {
                ErrorKind::Tls
            }
            Self::Server(error) if error.is_transient() => ErrorKind::Offline,
            Self::Server(elea_immich::Error::InvalidAddress(_)) => ErrorKind::InvalidAddress,
            Self::Server(elea_immich::Error::Unauthorized | elea_immich::Error::Forbidden) => ErrorKind::Unauthorized,
            Self::Elea(Elea::SignedOut) => ErrorKind::SignedOut,
            Self::Elea(Elea::AnotherServer(_)) => ErrorKind::AnotherServer,
            Self::Server(elea_immich::Error::UnsupportedVersion { .. }) => ErrorKind::UnsupportedServer,
            Self::Server(elea_immich::Error::ReadOnly) => ErrorKind::ReadOnly,
            Self::Elea(error) => match error.code() {
                Some(code::INVALID_CREDENTIALS) => ErrorKind::InvalidCredentials,
                Some(code::TOO_MANY_ATTEMPTS) => ErrorKind::TooManyAttempts,
                Some(code::ASSETS_NOT_FOUND | code::PLACE_NOT_FOUND) => ErrorKind::AssetsGone,
                Some(code::ASSET_TRASHED) => ErrorKind::AssetTrashed,
                Some(code::ASSET_NOT_STACKED) => ErrorKind::NotStacked,
                Some(code::DELETE_FORBIDDEN) => ErrorKind::NotContributor,
                Some(code::MOVE_FORBIDDEN) => ErrorKind::Unmovable,
                Some(code::NOT_A_PHOTO) => ErrorKind::NotAPhoto,
                Some(code::INVALID_EDIT) => ErrorKind::InvalidEdit,
                Some(code::TOO_MANY_PRESETS) => ErrorKind::TooManyPresets,
                Some(code::TOO_MANY_PINS) => ErrorKind::TooManyPins,
                Some(code::NOT_A_MEMBER | code::SHARED_LIBRARY_NOT_FOUND) => ErrorKind::NotMember,
                Some(code::SHARED_LIBRARY_EXISTS) => ErrorKind::SharedLibraryExists,
                Some(code::ALREADY_MEMBER) => ErrorKind::AlreadyMember,
                Some(code::ALREADY_INVITED) => ErrorKind::AlreadyInvited,
                Some(code::USER_NOT_FOUND) => ErrorKind::UnknownUser,
                Some(code::LIBRARY_INVITATION_NOT_FOUND) => ErrorKind::InvitationGone,
                Some(code::PERSON_NOT_FOUND) => ErrorKind::PersonGone,
                Some(code::FACES_NOT_FOUND | code::FACE_NOT_FOUND) => ErrorKind::FacesGone,
                Some(code::PICTURE_CHANGED) => ErrorKind::PictureChanged,
                Some(code::PLACE_TAKEN) => ErrorKind::PlaceTaken,
                Some(code::TOO_MANY_FACES) => ErrorKind::TooManyFaces,
                Some(code::FACE_NOT_DRAWN) => ErrorKind::FaceNotDrawn,
                Some(code::ANOTHER_LIBRARY) => ErrorKind::AnotherLibrary,
                Some(
                    code::EDIT_NOT_FOUND
                    | code::CORRECTION_NOT_FOUND
                    | code::PHOTO_EDIT_NOT_FOUND
                    | code::ALBUM_CHANGE_NOT_FOUND,
                ) => ErrorKind::UndoGone,
                Some(code::ALBUM_NOT_FOUND) => ErrorKind::AlbumGone,
                Some(code::ALBUM_FORBIDDEN) => ErrorKind::AlbumForbidden,
                Some(code::ALBUM_ENTRY_FORBIDDEN) => ErrorKind::AlbumEntryForbidden,
                Some(code::SMART_ALBUM) => ErrorKind::SmartAlbum,
                Some(code::ALBUM_MEMBER_NOT_FOUND) => ErrorKind::NotAlbumMember,
                Some(code::ALBUM_NOT_SHAREABLE) => ErrorKind::AlbumNotShareable,
                Some(code::LINK_NOT_FOUND) => ErrorKind::LinkGone,
                Some(code::INVALID_LINK_EXPIRY) => ErrorKind::LinkExpiryPast,
                Some(code::FUTURE_PHOTOS_NOT_ACCEPTED) => ErrorKind::FuturePhotosNotAccepted,
                Some(code::CRITERIA_GONE) => ErrorKind::CriteriaGone,
                Some(code::ASSET_NOT_IN_ALBUM) => ErrorKind::NotInAlbum,
                Some(code::DOWNLOADS_NOT_ALLOWED) => ErrorKind::DownloadsForbidden,
                Some(code::INVALID_CAPTURE_TIME) => ErrorKind::ImplausibleTime,
                Some(code::NO_CAPTURE_TIME) => ErrorKind::NoCaptureTime,
                Some(code::SEARCH_DISABLED | code::SEARCH_NOT_READY | code::SEARCH_UNAVAILABLE) => {
                    ErrorKind::SearchUnavailable
                }
                _ if error.is_transient() => ErrorKind::Offline,
                _ => ErrorKind::Other,
            },
            Self::Keyring(_) => ErrorKind::Keyring,
            Self::NotInAlbum => ErrorKind::NotInAlbum,
            Self::Unmovable => ErrorKind::Unmovable,
            Self::Trashed => ErrorKind::AssetTrashed,
            Self::NotAPhoto => ErrorKind::NotAPhoto,
            Self::LaterEdit => ErrorKind::LaterEdit,
            Self::NotMember => ErrorKind::NotMember,
            Self::UnknownUser => ErrorKind::UnknownUser,
            Self::UnknownLink => ErrorKind::LinkGone,
            Self::UnknownInvitation => ErrorKind::InvitationGone,
            Self::InvalidMoment => ErrorKind::ImplausibleTime,
            Self::UnknownCorrection => ErrorKind::UndoGone,
            Self::UnknownFace => ErrorKind::FacesGone,
            Self::PictureChanged => ErrorKind::PictureChanged,
            Self::PlaceTaken => ErrorKind::PlaceTaken,
            Self::Unsupported => ErrorKind::Unsupported,
            Self::SignInCancelled => ErrorKind::Cancelled,
            Self::SignInTimedOut => ErrorKind::TimedOut,
            _ => ErrorKind::Other,
        }
    }
}

/// Whether the connection failed in TLS: an untrusted certificate, or a server that speaks no TLS.
fn is_tls(error: &reqwest::Error) -> bool {
    let mut next: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(error) = next {
        if error.is::<rustls::Error>() {
            return true;
        }
        // The TLS layer reports through I/O errors, nested ones too, whose source() skips the error they wrap.
        next = match error.downcast_ref::<std::io::Error>().and_then(std::io::Error::get_ref) {
            Some(wrapped) => Some(wrapped),
            None => error.source(),
        };
    }
    false
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_follow_the_server_error() {
        let server = |error| Error::Server(error).kind();
        assert_eq!(server(elea_immich::Error::Unauthorized), ErrorKind::Unauthorized);
        assert_eq!(server(elea_immich::Error::Forbidden), ErrorKind::Unauthorized);
        assert_eq!(server(elea_immich::Error::ReadOnly), ErrorKind::ReadOnly);
        assert_eq!(server(elea_immich::Error::InvalidAddress("x".into())), ErrorKind::InvalidAddress);
        assert_eq!(server(elea_immich::Error::Server { status: 503, message: String::new() }), ErrorKind::Offline);
        assert_eq!(server(elea_immich::Error::Server { status: 400, message: String::new() }), ErrorKind::Other);
        assert_eq!(
            server(elea_immich::Error::UnsupportedVersion { found: "2.0.0".into(), required: "3.0.0".into() }),
            ErrorKind::UnsupportedServer
        );
        assert_eq!(Error::Keyring("locked".into()).kind(), ErrorKind::Keyring);
        assert_eq!(Error::SignedOut.kind(), ErrorKind::Other);
        assert_eq!(Error::NotInAlbum.kind(), ErrorKind::NotInAlbum);
        assert_eq!(Error::Unmovable.kind(), ErrorKind::Unmovable);
        assert_eq!(Error::Trashed.kind(), ErrorKind::AssetTrashed);
        assert_eq!(Error::NotAPhoto.kind(), ErrorKind::NotAPhoto);
        assert_eq!(Error::LaterEdit.kind(), ErrorKind::LaterEdit);
        assert_eq!(Error::NotMember.kind(), ErrorKind::NotMember);
        assert_eq!(Error::UnknownUser.kind(), ErrorKind::UnknownUser);
        assert_eq!(Error::UnknownLink.kind(), ErrorKind::LinkGone);
        assert_eq!(Error::UnknownInvitation.kind(), ErrorKind::InvitationGone);
        assert_eq!(Error::UnknownFace.kind(), ErrorKind::FacesGone);
        assert_eq!(Error::PictureChanged.kind(), ErrorKind::PictureChanged);
        assert_eq!(Error::PlaceTaken.kind(), ErrorKind::PlaceTaken);
        assert_eq!(Error::SignInCancelled.kind(), ErrorKind::Cancelled);
        assert_eq!(Error::SignInTimedOut.kind(), ErrorKind::TimedOut);
    }

    #[test]
    fn kinds_follow_the_elea_error() {
        use crate::elea::{Error as Elea, code};
        let api = |status, code: &str| {
            let (code, message) = (code.to_owned(), String::new());
            Error::Elea(Elea::Api { status, code, message, asset_ids: Vec::new() })
        };
        assert_eq!(Error::Elea(Elea::SignedOut).kind(), ErrorKind::SignedOut);
        assert_eq!(api(401, code::INVALID_CREDENTIALS).kind(), ErrorKind::InvalidCredentials);
        assert_eq!(api(429, code::TOO_MANY_ATTEMPTS).kind(), ErrorKind::TooManyAttempts);
        assert_eq!(api(404, code::ASSETS_NOT_FOUND).kind(), ErrorKind::AssetsGone);
        assert_eq!(api(409, code::ASSET_TRASHED).kind(), ErrorKind::AssetTrashed);
        assert_eq!(api(409, code::ASSET_NOT_STACKED).kind(), ErrorKind::NotStacked);
        assert_eq!(api(403, code::DELETE_FORBIDDEN).kind(), ErrorKind::NotContributor);
        assert_eq!(api(403, code::MOVE_FORBIDDEN).kind(), ErrorKind::Unmovable);
        assert_eq!(api(403, code::NOT_A_MEMBER).kind(), ErrorKind::NotMember);
        assert_eq!(api(404, code::SHARED_LIBRARY_NOT_FOUND).kind(), ErrorKind::NotMember);
        assert_eq!(api(409, code::SHARED_LIBRARY_EXISTS).kind(), ErrorKind::SharedLibraryExists);
        assert_eq!(api(409, code::ALREADY_MEMBER).kind(), ErrorKind::AlreadyMember);
        assert_eq!(api(409, code::ALREADY_INVITED).kind(), ErrorKind::AlreadyInvited);
        assert_eq!(api(404, code::USER_NOT_FOUND).kind(), ErrorKind::UnknownUser);
        assert_eq!(api(404, code::LIBRARY_INVITATION_NOT_FOUND).kind(), ErrorKind::InvitationGone);
        assert_eq!(api(404, code::PERSON_NOT_FOUND).kind(), ErrorKind::PersonGone);
        assert_eq!(api(404, code::FACES_NOT_FOUND).kind(), ErrorKind::FacesGone);
        assert_eq!(api(404, code::FACE_NOT_FOUND).kind(), ErrorKind::FacesGone);
        assert_eq!(api(409, code::PICTURE_CHANGED).kind(), ErrorKind::PictureChanged);
        assert_eq!(api(409, code::PLACE_TAKEN).kind(), ErrorKind::PlaceTaken);
        assert_eq!(api(409, code::TOO_MANY_FACES).kind(), ErrorKind::TooManyFaces);
        assert_eq!(api(409, code::FACE_NOT_DRAWN).kind(), ErrorKind::FaceNotDrawn);
        assert_eq!(api(409, code::ANOTHER_LIBRARY).kind(), ErrorKind::AnotherLibrary);
        assert_eq!(api(409, code::NOT_A_PHOTO).kind(), ErrorKind::NotAPhoto);
        assert_eq!(api(400, code::INVALID_EDIT).kind(), ErrorKind::InvalidEdit);
        assert_eq!(api(409, code::TOO_MANY_PRESETS).kind(), ErrorKind::TooManyPresets);
        assert_eq!(api(409, code::TOO_MANY_PINS).kind(), ErrorKind::TooManyPins);
        assert_eq!(api(404, code::PLACE_NOT_FOUND).kind(), ErrorKind::AssetsGone);
        assert_eq!(api(404, code::EDIT_NOT_FOUND).kind(), ErrorKind::UndoGone);
        assert_eq!(api(404, code::PHOTO_EDIT_NOT_FOUND).kind(), ErrorKind::UndoGone);
        assert_eq!(api(404, code::ALBUM_CHANGE_NOT_FOUND).kind(), ErrorKind::UndoGone);
        assert_eq!(api(404, code::ALBUM_NOT_FOUND).kind(), ErrorKind::AlbumGone);
        assert_eq!(api(403, code::ALBUM_FORBIDDEN).kind(), ErrorKind::AlbumForbidden);
        assert_eq!(api(403, code::ALBUM_ENTRY_FORBIDDEN).kind(), ErrorKind::AlbumEntryForbidden);
        assert_eq!(api(409, code::SMART_ALBUM).kind(), ErrorKind::SmartAlbum);
        assert_eq!(api(404, code::ALBUM_MEMBER_NOT_FOUND).kind(), ErrorKind::NotAlbumMember);
        assert_eq!(api(409, code::ALBUM_NOT_SHAREABLE).kind(), ErrorKind::AlbumNotShareable);
        assert_eq!(api(404, code::LINK_NOT_FOUND).kind(), ErrorKind::LinkGone);
        assert_eq!(api(400, code::INVALID_LINK_EXPIRY).kind(), ErrorKind::LinkExpiryPast);
        assert_eq!(api(409, code::FUTURE_PHOTOS_NOT_ACCEPTED).kind(), ErrorKind::FuturePhotosNotAccepted);
        assert_eq!(api(409, code::CRITERIA_GONE).kind(), ErrorKind::CriteriaGone);
        assert_eq!(api(404, code::ASSET_NOT_IN_ALBUM).kind(), ErrorKind::NotInAlbum);
        assert_eq!(api(403, code::DOWNLOADS_NOT_ALLOWED).kind(), ErrorKind::DownloadsForbidden);
        assert_eq!(api(409, code::SEARCH_DISABLED).kind(), ErrorKind::SearchUnavailable);
        assert_eq!(api(409, code::SEARCH_NOT_READY).kind(), ErrorKind::SearchUnavailable);
        // Not offline: the server is there, its model is not.
        assert_eq!(api(503, code::SEARCH_UNAVAILABLE).kind(), ErrorKind::SearchUnavailable);
        assert_eq!(api(503, "unavailable").kind(), ErrorKind::Offline);
        assert_eq!(api(409, "command_conflict").kind(), ErrorKind::Other);
        assert_eq!(Error::Elea(Elea::Malformed("x".into())).kind(), ErrorKind::Other);
    }

    /// A plain HTTP server, reached with `https`, fails in TLS; a closed port is offline.
    #[test]
    fn tells_tls_failures_from_unreachable_servers() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().expect("address").port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let _ = std::io::Write::write_all(&mut stream.expect("stream"), b"HTTP/1.1 200 OK\r\n\r\n");
            }
        });
        let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("listener").local_addr().expect("address");
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        let fail = |url: String| {
            let error = runtime.block_on(reqwest::get(url)).expect_err("a failure");
            Error::Elea(crate::elea::Error::Network(error)).kind()
        };
        assert_eq!(fail(format!("https://127.0.0.1:{port}/")), ErrorKind::Tls);
        assert_eq!(fail(format!("https://{closed}/")), ErrorKind::Offline);
    }
}
