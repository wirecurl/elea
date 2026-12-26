#pragma once

#include "elea-bridge/src/lib.rs.h"

#include <QImage>
#include <QMatrix4x4>
#include <QObject>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>
#include <QThreadPool>
#include <QtQml/qqmlregistration.h>

#include <array>
#include <cstdint>
#include <functional>
#include <memory>
#include <vector>

class QJSEngine;
class QQmlEngine;

QString toQString(rust::Str text);
rust::Str toRust(const QByteArray &utf8);
// qint64 and std::int64_t are distinct types of the same size, so the keys are copied.
std::vector<std::int64_t> toKeys(const QList<qint64> &keys);
rust::Slice<const std::int64_t> toRust(const std::vector<std::int64_t> &keys);
QString toQString(const rust::String &text);
// Copies the pixels; a null image when the bridge returned none.
QImage toQImage(const elea::bridge::Image &image);
// Of a map of the plane, given row by row.
QMatrix4x4 toQMatrix(const std::array<double, 9> &map);
// As PhotoLibrary::people lists them, but for the version of the cover.
QVariantMap toVariant(const elea::bridge::PersonSummary &person);

// The signed-in account and its local library. The only owner of the Rust library; everything
// else reaches it through bridge().
class PhotoLibrary : public QObject
{
    Q_OBJECT
    QML_NAMED_ELEMENT(Library)
    QML_SINGLETON
    // Problem and MemoryKind share value names, so QML names them in full: Library.Problem.Offline.
    Q_CLASSINFO("RegisterEnumClassesUnscoped", "false")
    Q_PROPERTY(bool signedIn READ signedIn NOTIFY accountChanged)
    Q_PROPERTY(Backend backend READ backend NOTIFY accountChanged)
    // The server signed this install out. The library stays on this computer until the user signs in again.
    Q_PROPERTY(bool expired READ expired NOTIFY accountChanged)
    Q_PROPERTY(QString server READ server NOTIFY accountChanged)
    Q_PROPERTY(QString userName READ userName NOTIFY accountChanged)
    // The email address on Immich, the username on Elea.
    Q_PROPERTY(QString login READ login NOTIFY accountChanged)
    Q_PROPERTY(bool readOnly READ readOnly NOTIFY accountChanged)
    // Without a trash the server deletes what is moved there for good, so that asks first.
    Q_PROPERTY(bool keepsTrash READ keepsTrash NOTIFY accountChanged)
    // Whether the server draws texture, clarity, haze and vignettes; an older one refuses them.
    Q_PROPERTY(bool drawsDetail READ drawsDetail NOTIFY accountChanged)
    // The same of grain.
    Q_PROPERTY(bool drawsGrain READ drawsGrain NOTIFY accountChanged)
    // The same of a perspective.
    Q_PROPERTY(bool drawsPerspective READ drawsPerspective NOTIFY accountChanged)
    // Immich's name for the colour of the user's initials, such as "purple"; may be empty.
    Q_PROPERTY(QString avatarColor READ avatarColor NOTIFY accountChanged)
    // Changes with the profile picture, shown as "image://asset/picture/<picture>"; empty without one.
    Q_PROPERTY(QString picture READ picture NOTIFY accountChanged)
    Q_PROPERTY(bool signingIn READ signingIn NOTIFY signingInChanged)
    Q_PROPERTY(bool signingOut READ signingOut NOTIFY signingOutChanged)
    // The page a sign-in through the browser waits on; empty while none does.
    Q_PROPERTY(QUrl browserPage READ browserPage NOTIFY browserPageChanged)
    // The user is a member of a shared library, so timelines can show either library or both.
    Q_PROPERTY(bool hasSharedLibrary READ hasSharedLibrary NOTIFY changed)
    Q_PROPERTY(LibraryFilter libraryFilter READ libraryFilter WRITE setLibraryFilter NOTIFY libraryFilterChanged)
    // For a map whose tiles the library keeps, so Qt keeps none.
    Q_PROPERTY(QString emptyMapCache READ emptyMapCache CONSTANT)
    Q_PROPERTY(bool refreshing READ refreshing NOTIFY refreshingChanged)
    // Why the last refresh failed; None once one succeeds.
    Q_PROPERTY(Problem problem READ problem NOTIFY problemChanged)
    Q_PROPERTY(QString problemDetails READ problemDetails NOTIFY problemChanged)
    // [{id, name, count, cover, coverChosen, start, end, about, takesPhotos, smart, own, viewer, read}], the most recent
    // first; cover is -1 without one, start and end are dates or undefined. about is what aboutAlbum() says, own that
    // the album is the user's, and takesPhotos that the user may add some. What is in one that is not read is not known
    // here.
    Q_PROPERTY(QVariantList albums READ albums NOTIFY changed)
    // [{id, name, favorite, hidden, shared, count, cover, coverVersion}]; name is empty for people nobody named yet,
    // count 0 on Immich, cover the face to pass to faceSource(), empty without one, and coverVersion changes with its
    // picture. Counting takes long in a large library, so the list follows a change a moment later.
    Q_PROPERTY(QVariantList people READ people NOTIFY peopleChanged)
    // [{id, name, group, count, cover}] that hold something, in the order they are listed in and empty unless they are
    // known; cover is where an Image shows it from. They follow a change a moment later, as the people do.
    Q_PROPERTY(QVariantList collections READ collections NOTIFY collectionsChanged)
    Q_PROPERTY(Collections collectionsState READ collectionsState NOTIFY collectionsChanged)
    // Whether everything the server has is here. Before that, a collection without photos may yet get some.
    Q_PROPERTY(bool collectionsComplete READ collectionsComplete NOTIFY collectionsChanged)
    // Whether the server recognises what photos show, as far as it has told.
    Q_PROPERTY(bool recognises READ recognises NOTIFY recognisesChanged)
    // [{kind, id}] of what the user pinned to the top of the collections, a PinKind each, in their order; id is the key of
    // a collection, the id of an album or a person or the city of a place, and else empty. Also of what the library shows
    // nothing of, such as an album that is no longer shared.
    Q_PROPERTY(QVariantList pins READ pins NOTIFY pinsChanged)
    // Whether there is anything to pin with, which an older server has not.
    Q_PROPERTY(bool offersPins READ offersPins NOTIFY pinsChanged)
    // Every collection there is, as [{value, label, recognised}]; those with recognised need a server that does.
    Q_PROPERTY(QVariantList collectionChoices READ collectionChoices CONSTANT)
    // [{city, name, country, cityNames, areaNames, count, cover}], the most photographed first: `city` tells a place
    // apart, `name` is what it is called in the user's language, and the lists hold what to find it by.
    Q_PROPERTY(QVariantList places READ places NOTIFY changed)
    // [{id, kind, year, days, personName, count, cover}], the newest first: this day in earlier years of an Elea
    // library, the memories due that Immich put together;
    // days names the day the photos were taken, or both for 28 and 29 February.
    Q_PROPERTY(QVariantList memories READ memories NOTIFY memoriesChanged)
    // Changes that have not reached the server yet.
    Q_PROPERTY(int pendingChanges READ pendingChanges NOTIFY queueChanged)
    // What holds them up; None while nothing does.
    Q_PROPERTY(Problem queueProblem READ queueProblem NOTIFY queueChanged)
    // What needs the user's attention, then the albums others share with the user, then what others put in the trash of
    // what the user added to the shared library, each the newest first. The first are
    // [{id, title, text, page, updatedAt, seen, deviceId, device}]: page says where in the web app to look, and only a
    // phone or tablet that stopped backing up has an id. The albums are
    // [{id, title, text, album, name, updatedAt, seen}]. The last are
    // [{id, names, people, updatedAt, seen, count, deleted, keys, previews}]: names lists who did, people counts them;
    // keys are the assets the library shows in the trash, previews the latest few of them. Empty on Immich.
    Q_PROPERTY(QVariantList notices READ notices NOTIFY noticesChanged)
    Q_PROPERTY(int unseenNotices READ unseenNotices NOTIFY noticesChanged)
    // Whether the server said if the user gets notices; until then trashNotices means nothing.
    Q_PROPERTY(bool noticeSettingsKnown READ noticeSettingsKnown NOTIFY noticesChanged)
    // The user is told when others put their photos in the trash, on every client.
    Q_PROPERTY(bool trashNotices READ trashNotices NOTIFY noticesChanged)
    // A notice is being marked seen, or the setting changed, on the server.
    Q_PROPERTY(bool savingNotices READ savingNotices NOTIFY savingNoticesChanged)

public:
    enum class Problem {
        None,
        Offline,
        InvalidAddress,
        Unauthorized,
        SignedOut,
        UnsupportedServer,
        ReadOnly,
        Keyring,
        InvalidCredentials,
        TooManyAttempts,
        Tls,
        AnotherServer,
        AssetsGone,
        AssetTrashed,
        NotStacked,
        NotContributor,
        Unmovable,
        NotMember,
        SharedLibraryExists,
        AlreadyMember,
        AlreadyInvited,
        UnknownUser,
        InvitationGone,
        PersonGone,
        FacesGone,
        AnotherLibrary,
        UndoGone,
        PictureChanged,
        // The photo was edited elsewhere meanwhile.
        EditOutdated,
        PlaceTaken,
        TooManyFaces,
        FaceNotDrawn,
        NotAPhoto,
        LaterEdit,
        InvalidEdit,
        TooManyPresets,
        TooManyPins,
        ImplausibleTime,
        NoCaptureTime,
        Unsupported,
        Cancelled,
        TimedOut,
        SearchUnavailable,
        AlbumGone,
        AlbumForbidden,
        AlbumEntryForbidden,
        SmartAlbum,
        NotAlbumMember,
        AlbumNotShareable,
        LinkGone,
        LinkExpiryPast,
        FuturePhotosNotAccepted,
        CriteriaGone,
        NotInAlbum,
        DownloadsForbidden,
        Other
    };
    Q_ENUM(Problem)

    enum class Backend { Immich, Elea };
    Q_ENUM(Backend)

    enum class LibraryFilter { All, Personal, Shared };
    Q_ENUM(LibraryFilter)

    // How an album shows its photos: by when they were taken, or by what was added last.
    enum class AlbumOrder { Oldest, Newest, Added };
    Q_ENUM(AlbumOrder)

    // Whether the library can say what is in the collections: not yet read, known, not before it has fetched where some
    // photos belong, or not from a server as old as this one.
    enum class Collections { Unread, Known, Incomplete, Untold };
    Q_ENUM(Collections)

    enum class CollectionGroup { ForYou, Content, MediaTypes };
    Q_ENUM(CollectionGroup)

    // What can be pinned; Places is the page of all of them.
    enum class PinKind { Favorites, Places, Collection, Album, Person, Place };
    Q_ENUM(PinKind)

    // What a server recognises in a photo and the user can correct.
    enum class Content { Document, Receipt, Handwriting, Illustration };
    Q_ENUM(Content)

    enum class MemoryKind { OnThisDay, Birthday, Other };
    Q_ENUM(MemoryKind)

    // Throws rust::Error when the store cannot be opened.
    PhotoLibrary(const QString &dataDirectory, const QString &cacheDirectory);
    ~PhotoLibrary() override;

    static void setInstance(PhotoLibrary *library);
    static PhotoLibrary *create(QQmlEngine *, QJSEngine *);

    const elea::bridge::Library &bridge() const;
    // Runs blocking calls into the bridge; ends before the bridge does.
    QThreadPool &workers();
    // As the workers, for one call at a time that takes so long that the others cannot wait for it.
    QThreadPool &longWorker();
    // Whether a change was made; when not, changeFailed() says why.
    bool report(const elea::bridge::Outcome &outcome);
    // The same for a change of edits, or of what photos were recognised as; {count, undo} as turn() returns it.
    QVariant reportEdited(const elea::bridge::PhotosEdited &edited);
    // What the library answered about the collections.
    void setCollections(const elea::bridge::Collections &collections);
    // The same of the pins.
    void setPins(const elea::bridge::Pins &pins);
    // The same for photos of an album; filed() tells what came of it.
    void reportFiled(const QString &albumId, bool added, const elea::bridge::AlbumChanged &changed);

    // Whose an album is, who else sees it, that it fills itself and whether its criteria need a look.
    static QStringList aboutAlbum(const elea::bridge::AlbumSummary &album);

    bool signedIn() const;
    Backend backend() const;
    bool expired() const;
    QString server() const;
    QString userName() const;
    QString login() const;
    bool readOnly() const;
    bool keepsTrash() const;
    bool drawsDetail() const;
    bool drawsGrain() const;
    bool drawsPerspective() const;
    QString avatarColor() const;
    QString picture() const;
    bool signingIn() const;
    bool signingOut() const;
    QUrl browserPage() const;
    bool hasSharedLibrary() const;
    LibraryFilter libraryFilter() const;
    void setLibraryFilter(LibraryFilter filter);
    QString emptyMapCache() const { return m_emptyMapCache; }
    bool refreshing() const;
    Problem problem() const;
    QString problemDetails() const;
    QVariantList albums() const;
    QVariantList people() const;
    QVariantList collections() const;
    Collections collectionsState() const;
    bool collectionsComplete() const;
    bool recognises() const;
    QVariantList pins() const;
    bool offersPins() const;
    static QVariantList collectionChoices();
    QVariantList places() const;
    QVariantList memories() const;
    int pendingChanges() const;
    Problem queueProblem() const;
    QVariantList notices() const;
    int unseenNotices() const;
    bool noticeSettingsKnown() const;
    bool trashNotices() const;
    bool savingNotices() const;

    // Checks the server and the key in the background; ends in accountChanged or signInFailed.
    Q_INVOKABLE void signIn(const QString &server, const QString &apiKey, bool readOnly);
    // Signs this computer in to an Elea server as a device, in the background; ends like signIn.
    Q_INVOKABLE void signInElea(const QString &server, const QString &username, const QString &password);
    // Signs this computer in to an Elea server through the system browser, where the user signs in and allows it;
    // ends like signIn.
    Q_INVOKABLE void signInWithBrowser(const QString &server);
    // Ends the wait for the browser without reporting a failure.
    Q_INVOKABLE void cancelBrowserSignIn();
    // On an Elea server this needs the server, which signs the device out; ends in accountChanged or
    // signOutFailed.
    Q_INVOKABLE void signOut();
    Q_INVOKABLE void refresh();
    // Where an Image shows an asset from, in size small, regular, large or full, or from before it was edited: unedited
    // or untouched, as AssetImageProvider has them; empty for the key -1. It changes with the picture, as when the photo
    // is edited, but only once it is asked for again.
    Q_INVOKABLE QString imageSource(qint64 key, const QString &size) const;
    // The same for a version that is known already.
    static QString imageAddress(qint64 key, const QString &size, quint32 version);
    // The same for the picture of a face, or of a person on Immich; empty for none.
    Q_INVOKABLE QString faceSource(const QString &id) const;
    // Where a media player streams the video of an asset from, an address for this player alone; empty when it cannot.
    // It gives the light version if there is one, or the original.
    Q_INVOKABLE QUrl videoUrl(qint64 key, bool original = false) const;
    // Emits originalFound() if a player got the light version of an original it can play as well from this address.
    Q_INVOKABLE void lookForOriginal(const QUrl &video);
    // Empty unless the asset is a Live Photo.
    Q_INVOKABLE QUrl liveVideoUrl(qint64 key) const;
    // Where the map loads its tiles for such a screen from, up to "{z}/{x}/{y}.png"; empty when there is none.
    Q_INVOKABLE QString mapTiles(qreal devicePixelRatio) const;
    // A sentence for the user explaining the problem.
    Q_INVOKABLE static QString describe(Problem problem);
    // The same for what is not kept until the server is back, unlike a change to the photos.
    Q_INVOKABLE static QString describeLive(Problem problem);

    // Each change shows at once and reaches the server in the background. One that cannot be made
    // ends in changeFailed, at once or once the server refused it.
    Q_INVOKABLE void setFavorite(const QList<qint64> &keys, bool favorite);
    Q_INVOKABLE void setArchived(const QList<qint64> &keys, bool archived);
    Q_INVOKABLE void trash(const QList<qint64> &keys);
    Q_INVOKABLE void restore(const QList<qint64> &keys);
    // Only once the user confirmed it.
    Q_INVOKABLE void deletePermanently(const QList<qint64> &keys);
    // Only once the user confirmed it.
    Q_INVOKABLE void emptyTrash();
    // The id of the new album; empty when it could not be queued, and changeFailed() says why. Elea only, like renaming
    // and deleting.
    Q_INVOKABLE QString createAlbum(const QString &name);
    Q_INVOKABLE void renameAlbum(const QString &albumId, const QString &name);
    // For everyone who sees it; only once the user confirmed it. False when it could not be queued.
    Q_INVOKABLE bool deleteAlbum(const QString &albumId);
    // Told by filed().
    Q_INVOKABLE void addToAlbum(const QString &albumId, const QList<qint64> &keys);
    Q_INVOKABLE void removeFromAlbum(const QString &albumId, const QList<qint64> &keys);
    // Takes back what filed() told about.
    Q_INVOKABLE void undoInAlbum(const QString &undo);
    // Has an album of the user's shown by the asset, or by the one the server picks when the key is negative. Whether
    // that could be queued; when not, changeFailed() says why. Elea only.
    Q_INVOKABLE bool setAlbumCover(const QString &albumId, qint64 key);
    // A pin is one as in pins. Pins it after all others, or takes it away.
    Q_INVOKABLE void setPinned(const QVariantMap &pin, bool pinned);
    // Right before another one, or to the end when that is empty.
    Q_INVOKABLE void movePin(const QVariantMap &pin, const QVariantMap &before);
    // On this computer alone; for the albums of an Elea account.
    Q_INVOKABLE void setAlbumOrder(const QString &albumId, PhotoLibrary::AlbumOrder order);
    Q_INVOKABLE void setDescription(qint64 key, const QString &description);
    // Clockwise by quarters. {count, undo}: how many photos show differently now, and what undoEdits() takes, empty when
    // there is nothing to undo; undefined when it failed.
    Q_INVOKABLE QVariant turn(const QList<qint64> &keys, int quarters);
    // Back to what the files show; returns the same.
    Q_INVOKABLE QVariant resetEdits(const QList<qint64> &keys);
    // Keeps the light and colour of a photo for others, until the user signs out. Whether there is any, otherwise what
    // was copied before stays; undefined when it failed.
    Q_INVOKABLE QVariant copyColour(qint64 key);
    Q_INVOKABLE bool hasCopiedColour() const;
    // Gives photos the light and colour copied last in place of their own; returns the same as turn().
    Q_INVOKABLE QVariant pasteColour(const QList<qint64> &keys);
    Q_INVOKABLE void undoEdits(const QString &undo);
    // What a photo was recognised as, a list of Content; undefined where that is not known, as of a video.
    Q_INVOKABLE QVariant contents(qint64 key) const;
    static QVariant contentsOf(const elea::bridge::PhotoContents &contents);
    // What the photos of a collection were recognised as; undefined where that cannot be corrected.
    Q_INVOKABLE static QVariant contentOf(const QString &collection);
    Q_INVOKABLE static QString contentName(PhotoLibrary::Content content);
    // Says of those of the photos that show this that they do not; returns the same as turn(), for undoContents().
    Q_INVOKABLE QVariant denyContent(const QList<qint64> &keys, PhotoLibrary::Content content);
    // Says that a photo shows just what is in the list of Content; returns the same.
    Q_INVOKABLE QVariant recognise(qint64 key, const QList<int> &contents);
    Q_INVOKABLE void undoContents(const QString &undo);
    // What there is of a photo from before it was edited, as {sizes, isOriginal, map}: the sizes imageSource() takes for
    // it, the best first and none when it is not edited, whether the first is the photo as it was taken, and where a
    // point of the picture shown lies in these, both in parts of the picture. A file that came with its edit and cannot
    // be decoded here is not among them, so isOriginal is false then.
    Q_INVOKABLE QVariantMap originals(qint64 key) const;
    // Shows the stack of the asset as this one, for everyone who sees the library.
    Q_INVOKABLE void setKeyPhoto(qint64 key);
    // Into the shared library, or back into the user's personal one: all of them, which moved() reports, or none.
    Q_INVOKABLE void moveToLibrary(const QList<qint64> &keys, bool shared);
    // {personal, shared, others}: whether some of the assets are in either library, and whether someone else added
    // some of the shared ones, which only they can move back.
    Q_INVOKABLE QVariantMap whereabouts(const QList<qint64> &keys) const;
    // On the server, in the background; a failure ends in changeFailed.
    Q_INVOKABLE void markNoticeSeen(const QString &id);
    // The user does not back up from this device any more, so its silence is no news; ends in deviceRetired or changeFailed.
    Q_INVOKABLE void retireDevice(const QString &id, const QString &name);
    Q_INVOKABLE void setTrashNotices(bool on);

signals:
    // The local library changed; timelines and lists read it again.
    void changed();
    // The library changed, or a new day began.
    void memoriesChanged();
    void peopleChanged();
    void collectionsChanged();
    void pinsChanged();
    void recognisesChanged();
    void accountChanged();
    void signingInChanged();
    // Also when signing in again as the same account, which changes nothing.
    void signInSucceeded();
    void signInFailed(PhotoLibrary::Problem problem, const QString &details);
    void signingOutChanged();
    void browserPageChanged();
    void signOutFailed(PhotoLibrary::Problem problem, const QString &details);
    void libraryFilterChanged();
    void refreshingChanged();
    void problemChanged();
    void queueChanged();
    // A change was refused, or undone because the server rejected it: why, and the details.
    void changeFailed(PhotoLibrary::Problem problem, const QString &details);
    // A change went to the others without these, which are gone, in the trash or not ready for it.
    void photosLeftOut(int count);
    // keys are the assets that were not there already, as qint64; reversible when the user can move all of them back.
    void moved(const QVariantList &keys, bool shared, bool reversible);
    // So many photos were added to the album of this name, or taken out of it; none when all were as wanted already.
    // undo is what undoInAlbum() takes.
    void filed(const QString &album, bool added, int count, const QString &undo);
    void noticesChanged();
    void deviceRetired(const QString &name);
    void savingNoticesChanged();
    // The invitations into the shared library or the rules for sharing.
    void sharingChanged();
    // The user has other presets than before.
    void presetsChanged();
    // How asking the server for what is in an album went: None, or why that failed.
    void albumRead(const QString &id, PhotoLibrary::Problem problem);
    // What plays from this address is the light version of an original that can be played instead.
    void originalFound(const QUrl &video);

private:
    class Events;
    friend class Events;
    class Opener;
    friend class Opener;

    void deliver(elea::bridge::EventKind kind, elea::bridge::ErrorKind error, const QString &message, int count,
                 const QString &album);
    void setAccount(const elea::bridge::Account &account);
    void setProblem(Problem problem, const QString &details);
    void readQueue();
    void readPeople();
    void readCollections();
    void readPins();
    void readNotices();
    // Runs a call about notices on the workers, then reads them again; done runs when it succeeded.
    void saveNotices(std::function<elea::bridge::Outcome()> call, std::function<void()> done = [] {});
    void startSignIn(std::function<elea::bridge::SignInResult()> call);
    void setBrowserPage(const QUrl &page);

    rust::Box<elea::bridge::Library> m_bridge;
    elea::bridge::Account m_account;
    const QString m_emptyMapCache;
    bool m_signingIn = false;
    bool m_signingOut = false;
    QUrl m_browserPage;
    bool m_cancellingBrowserSignIn = false;
    bool m_refreshing = false;
    Problem m_problem = Problem::None;
    QString m_problemDetails;
    int m_pendingChanges = 0;
    Problem m_queueProblem = Problem::None;
    QVariantList m_people;
    bool m_readingPeople = false;
    // They changed again while they were being read.
    bool m_peopleStale = false;
    QVariantList m_collections;
    Collections m_collectionsState = Collections::Unread;
    bool m_collectionsComplete = false;
    bool m_recognises = false;
    QVariantList m_pins;
    bool m_offersPins = false;
    bool m_readingCollections = false;
    bool m_collectionsStale = false;
    QVariantList m_notices;
    int m_unseenNotices = 0;
    bool m_noticeSettingsKnown = false;
    bool m_trashNotices = false;
    int m_noticeCalls = 0;
    // Destroyed before the bridge, so no work outlives them.
    QThreadPool m_pool;
    QThreadPool m_longWorker;
    // Apart from the calls to the server, which may take long to fail.
    QThreadPool m_readers;
};

// The problem the user is told about for an error from the library.
PhotoLibrary::Problem toProblem(elea::bridge::ErrorKind kind);
