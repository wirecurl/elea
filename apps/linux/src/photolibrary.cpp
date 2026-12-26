#include "photolibrary.h"

#include "alerts.h"
#include "bridge/events.h"
#include "collections.h"
#include "contentsearch.h"
#include "countries.h"
#include "librarycall.h"
#include "memorydays.h"

#include <QCollator>
#include <QDateTime>
#include <QDesktopServices>
#include <QGuiApplication>
#include <QImageReader>
#include <QJSEngine>
#include <QLocale>
#include <QMediaFormat>
#include <QPointer>
#include <QSysInfo>
#include <QTimeZone>
#include <QTimer>

#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstring>
#include <optional>
#include <vector>

using namespace Qt::StringLiterals;

namespace {

PhotoLibrary *s_instance = nullptr;

QVariantList toList(const rust::Vec<std::int64_t> &keys)
{
    QVariantList list;
    list.reserve(qsizetype(keys.size()));
    for (const std::int64_t key : keys)
        list.append(qint64(key));
    return list;
}

QStringList namesOf(const rust::Vec<rust::String> &names)
{
    QStringList list;
    list.reserve(qsizetype(names.size()));
    for (const rust::String &name : names)
        list.append(toQString(name));
    return list;
}

PhotoLibrary::Collections toState(elea::bridge::CollectionsState state)
{
    switch (state) {
    case elea::bridge::CollectionsState::Known:
        return PhotoLibrary::Collections::Known;
    case elea::bridge::CollectionsState::Incomplete:
        return PhotoLibrary::Collections::Incomplete;
    case elea::bridge::CollectionsState::Untold:
        return PhotoLibrary::Collections::Untold;
    }
    Q_UNREACHABLE_RETURN(PhotoLibrary::Collections::Unread);
}

// In the same order.
static_assert(int(PhotoLibrary::Content::Document) == int(elea::bridge::PhotoContent::Document));
static_assert(int(PhotoLibrary::Content::Receipt) == int(elea::bridge::PhotoContent::Receipt));
static_assert(int(PhotoLibrary::Content::Handwriting) == int(elea::bridge::PhotoContent::Handwriting));
static_assert(int(PhotoLibrary::Content::Illustration) == int(elea::bridge::PhotoContent::Illustration));

elea::bridge::PhotoContent toBridge(PhotoLibrary::Content content)
{
    return elea::bridge::PhotoContent(content);
}

// In the same order.
static_assert(int(PhotoLibrary::PinKind::Favorites) == int(elea::bridge::PinKind::Favorites));
static_assert(int(PhotoLibrary::PinKind::Places) == int(elea::bridge::PinKind::Places));
static_assert(int(PhotoLibrary::PinKind::Collection) == int(elea::bridge::PinKind::Collection));
static_assert(int(PhotoLibrary::PinKind::Album) == int(elea::bridge::PinKind::Album));
static_assert(int(PhotoLibrary::PinKind::Person) == int(elea::bridge::PinKind::Person));
static_assert(int(PhotoLibrary::PinKind::Place) == int(elea::bridge::PinKind::Place));

elea::bridge::Pin toPin(const QVariantMap &pin)
{
    return {elea::bridge::PinKind(pin.value(u"kind"_s).toInt()), rust::String(pin.value(u"id"_s).toString().toStdString())};
}

// The codecs Qt Multimedia decodes here, by the names the Elea server uses; it transcodes anything else.
QByteArray decodedCodecs()
{
    QStringList names;
    // Not const: Qt declares the codec queries without it.
    QMediaFormat format;
    for (const auto codec : format.supportedVideoCodecs(QMediaFormat::Decode)) {
        switch (codec) {
        case QMediaFormat::VideoCodec::H264:
            names << u"h264"_s;
            break;
        case QMediaFormat::VideoCodec::H265:
            names << u"hevc"_s;
            break;
        case QMediaFormat::VideoCodec::VP9:
            names << u"vp9"_s;
            break;
        case QMediaFormat::VideoCodec::AV1:
            names << u"av1"_s;
            break;
        default:
            break;
        }
    }
    for (const auto codec : format.supportedAudioCodecs(QMediaFormat::Decode)) {
        switch (codec) {
        case QMediaFormat::AudioCodec::AAC:
            names << u"aac"_s;
            break;
        case QMediaFormat::AudioCodec::MP3:
            names << u"mp3"_s;
            break;
        case QMediaFormat::AudioCodec::Opus:
            names << u"opus"_s;
            break;
        default:
            break;
        }
    }
    names.removeDuplicates();
    return names.join(u',').toUtf8();
}

// How the server lists this computer among the user's devices.
QByteArray deviceName()
{
    const QString host = QSysInfo::machineHostName();
    return (host.isEmpty() ? QSysInfo::prettyProductName() : host).toUtf8();
}

} // namespace

PhotoLibrary::Problem toProblem(elea::bridge::ErrorKind kind)
{
    using elea::bridge::ErrorKind;
    switch (kind) {
    case ErrorKind::None:
        return PhotoLibrary::Problem::None;
    case ErrorKind::Offline:
        return PhotoLibrary::Problem::Offline;
    case ErrorKind::InvalidAddress:
        return PhotoLibrary::Problem::InvalidAddress;
    case ErrorKind::Unauthorized:
        return PhotoLibrary::Problem::Unauthorized;
    case ErrorKind::SignedOut:
        return PhotoLibrary::Problem::SignedOut;
    case ErrorKind::UnsupportedServer:
        return PhotoLibrary::Problem::UnsupportedServer;
    case ErrorKind::ReadOnly:
        return PhotoLibrary::Problem::ReadOnly;
    case ErrorKind::Keyring:
        return PhotoLibrary::Problem::Keyring;
    case ErrorKind::InvalidCredentials:
        return PhotoLibrary::Problem::InvalidCredentials;
    case ErrorKind::TooManyAttempts:
        return PhotoLibrary::Problem::TooManyAttempts;
    case ErrorKind::Tls:
        return PhotoLibrary::Problem::Tls;
    case ErrorKind::AnotherServer:
        return PhotoLibrary::Problem::AnotherServer;
    case ErrorKind::AssetsGone:
        return PhotoLibrary::Problem::AssetsGone;
    case ErrorKind::AssetTrashed:
        return PhotoLibrary::Problem::AssetTrashed;
    case ErrorKind::NotStacked:
        return PhotoLibrary::Problem::NotStacked;
    case ErrorKind::NotContributor:
        return PhotoLibrary::Problem::NotContributor;
    case ErrorKind::Unmovable:
        return PhotoLibrary::Problem::Unmovable;
    case ErrorKind::NotMember:
        return PhotoLibrary::Problem::NotMember;
    case ErrorKind::SharedLibraryExists:
        return PhotoLibrary::Problem::SharedLibraryExists;
    case ErrorKind::AlreadyMember:
        return PhotoLibrary::Problem::AlreadyMember;
    case ErrorKind::AlreadyInvited:
        return PhotoLibrary::Problem::AlreadyInvited;
    case ErrorKind::UnknownUser:
        return PhotoLibrary::Problem::UnknownUser;
    case ErrorKind::InvitationGone:
        return PhotoLibrary::Problem::InvitationGone;
    case elea::bridge::ErrorKind::PersonGone:
        return PhotoLibrary::Problem::PersonGone;
    case elea::bridge::ErrorKind::FacesGone:
        return PhotoLibrary::Problem::FacesGone;
    case elea::bridge::ErrorKind::AnotherLibrary:
        return PhotoLibrary::Problem::AnotherLibrary;
    case elea::bridge::ErrorKind::UndoGone:
        return PhotoLibrary::Problem::UndoGone;
    case ErrorKind::PictureChanged:
        return PhotoLibrary::Problem::PictureChanged;
    case ErrorKind::EditOutdated:
        return PhotoLibrary::Problem::EditOutdated;
    case ErrorKind::PlaceTaken:
        return PhotoLibrary::Problem::PlaceTaken;
    case ErrorKind::TooManyFaces:
        return PhotoLibrary::Problem::TooManyFaces;
    case ErrorKind::FaceNotDrawn:
        return PhotoLibrary::Problem::FaceNotDrawn;
    case ErrorKind::NotAPhoto:
        return PhotoLibrary::Problem::NotAPhoto;
    case ErrorKind::LaterEdit:
        return PhotoLibrary::Problem::LaterEdit;
    case ErrorKind::InvalidEdit:
        return PhotoLibrary::Problem::InvalidEdit;
    case ErrorKind::TooManyPresets:
        return PhotoLibrary::Problem::TooManyPresets;
    case ErrorKind::TooManyPins:
        return PhotoLibrary::Problem::TooManyPins;
    case ErrorKind::ImplausibleTime:
        return PhotoLibrary::Problem::ImplausibleTime;
    case ErrorKind::NoCaptureTime:
        return PhotoLibrary::Problem::NoCaptureTime;
    case ErrorKind::Unsupported:
        return PhotoLibrary::Problem::Unsupported;
    case elea::bridge::ErrorKind::Cancelled:
        return PhotoLibrary::Problem::Cancelled;
    case elea::bridge::ErrorKind::TimedOut:
        return PhotoLibrary::Problem::TimedOut;
    case elea::bridge::ErrorKind::SearchUnavailable:
        return PhotoLibrary::Problem::SearchUnavailable;
    case ErrorKind::AlbumGone:
        return PhotoLibrary::Problem::AlbumGone;
    case ErrorKind::AlbumForbidden:
        return PhotoLibrary::Problem::AlbumForbidden;
    case ErrorKind::AlbumEntryForbidden:
        return PhotoLibrary::Problem::AlbumEntryForbidden;
    case ErrorKind::SmartAlbum:
        return PhotoLibrary::Problem::SmartAlbum;
    case ErrorKind::NotAlbumMember:
        return PhotoLibrary::Problem::NotAlbumMember;
    case ErrorKind::AlbumNotShareable:
        return PhotoLibrary::Problem::AlbumNotShareable;
    case ErrorKind::LinkGone:
        return PhotoLibrary::Problem::LinkGone;
    case ErrorKind::LinkExpiryPast:
        return PhotoLibrary::Problem::LinkExpiryPast;
    case ErrorKind::FuturePhotosNotAccepted:
        return PhotoLibrary::Problem::FuturePhotosNotAccepted;
    case ErrorKind::CriteriaGone:
        return PhotoLibrary::Problem::CriteriaGone;
    case ErrorKind::NotInAlbum:
        return PhotoLibrary::Problem::NotInAlbum;
    case ErrorKind::DownloadsForbidden:
        return PhotoLibrary::Problem::DownloadsForbidden;
    case ErrorKind::Other:
        break;
    }
    return PhotoLibrary::Problem::Other;
}

rust::Str toRust(const QByteArray &utf8)
{
    return {utf8.constData(), size_t(utf8.size())};
}

std::vector<std::int64_t> toKeys(const QList<qint64> &keys)
{
    return {keys.begin(), keys.end()};
}

rust::Slice<const std::int64_t> toRust(const std::vector<std::int64_t> &keys)
{
    return {keys.data(), keys.size()};
}

QString toQString(rust::Str text)
{
    return QString::fromUtf8(text.data(), qsizetype(text.size()));
}

QString toQString(const rust::String &text)
{
    return QString::fromUtf8(text.data(), qsizetype(text.size()));
}

QImage toQImage(const elea::bridge::Image &image)
{
    if (image.pixels.empty() || image.pixels.size() != size_t(image.width) * image.height * 4)
        return {};
    QImage result(int(image.width), int(image.height), QImage::Format_RGBA8888);
    // Four bytes per pixel keep every row aligned, so QImage adds no padding.
    std::memcpy(result.bits(), image.pixels.data(), image.pixels.size());
    return result;
}

QMatrix4x4 toQMatrix(const std::array<double, 9> &map)
{
    const auto &[a, b, c, d, e, f, g, h, i] = map;
    return {float(a), float(b), 0, float(c), //
            float(d), float(e), 0, float(f), //
            0,        0,        1, 0,        //
            float(g), float(h), 0, float(i)};
}

QVariantMap toVariant(const elea::bridge::PersonSummary &person)
{
    return {{u"id"_s, toQString(person.id)},   {u"name"_s, toQString(person.name)}, {u"favorite"_s, person.favorite},
            {u"hidden"_s, person.hidden},      {u"shared"_s, person.shared},        {u"count"_s, person.count},
            {u"cover"_s, toQString(person.cover)}};
}

// Hands events from the library's threads to the GUI thread.
class PhotoLibrary::Events final : public elea::bridge::EventSink
{
public:
    explicit Events(PhotoLibrary *library)
        : m_library(library)
    {
    }

    void deliver(elea::bridge::EventKind kind, elea::bridge::ErrorKind error, rust::Str message,
                 std::uint32_t count, rust::Str album) const override
    {
        QMetaObject::invokeMethod(
            m_library, [library = m_library, kind, error, text = toQString(message), count, id = toQString(album)] {
                library->deliver(kind, error, text, int(count), id);
            },
            Qt::QueuedConnection);
    }

private:
    PhotoLibrary *const m_library;
};

// Hands the page of a sign-in through the browser to the GUI thread, which shows it and opens the browser.
class PhotoLibrary::Opener final : public elea::bridge::BrowserOpener
{
public:
    explicit Opener(PhotoLibrary *library)
        : m_library(library)
    {
    }

    void open(rust::Str url) const override
    {
        QMetaObject::invokeMethod(
            m_library, [library = m_library, page = QUrl(toQString(url))] {
                library->setBrowserPage(page);
                QDesktopServices::openUrl(page);
            },
            Qt::QueuedConnection);
    }

private:
    PhotoLibrary *const m_library;
};

PhotoLibrary::PhotoLibrary(const QString &dataDirectory, const QString &cacheDirectory)
    : m_bridge(elea::bridge::open_library(toRust(dataDirectory.toUtf8()), toRust(cacheDirectory.toUtf8()),
                                            std::make_unique<Events>(this)))
    , m_account(m_bridge->account())
    , m_emptyMapCache(cacheDirectory + u"/map"_s)
{
    m_pool.setMaxThreadCount(1);
    m_longWorker.setMaxThreadCount(1);
    const QByteArray codecs = decodedCodecs();
    m_bridge->set_video_codecs(toRust(codecs));
    readQueue();
    readPeople();
    readCollections();
    readPins();
    readNotices();

    connect(this, &PhotoLibrary::changed, this, &PhotoLibrary::memoriesChanged);
    // Looks at the clock: a timer set to midnight would be late once the computer slept.
    auto *dayTimer = new QTimer(this);
    connect(dayTimer, &QTimer::timeout, this, [this, day = QDate::currentDate()]() mutable {
        const QDate today = QDate::currentDate();
        if (today == day)
            return;
        day = today;
        emit memoriesChanged();
        // Something was added or edited too long ago now.
        readCollections();
    });
    dayTimer->start(std::chrono::minutes(1));
}

PhotoLibrary::~PhotoLibrary()
{
    m_bridge->cancel_browser_sign_in();
    m_pool.waitForDone();
    m_longWorker.waitForDone();
    m_readers.waitForDone();
    if (s_instance == this)
        s_instance = nullptr;
}

void PhotoLibrary::setInstance(PhotoLibrary *library)
{
    s_instance = library;
}

PhotoLibrary *PhotoLibrary::create(QQmlEngine *, QJSEngine *)
{
    Q_ASSERT(s_instance);
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

const elea::bridge::Library &PhotoLibrary::bridge() const
{
    return *m_bridge;
}

QString PhotoLibrary::imageSource(qint64 key, const QString &size) const
{
    if (key < 0)
        return {};
    quint32 version = 0;
    try {
        version = m_bridge->version(key);
    } catch (const rust::Error &) {
        // The store is unreadable; so is the picture, which says so.
    }
    return imageAddress(key, size, version);
}

QString PhotoLibrary::imageAddress(qint64 key, const QString &size, quint32 version)
{
    return u"image://asset/%1/%2/%3"_s.arg(QString::number(key), size, QString::number(version));
}

QString PhotoLibrary::faceSource(const QString &id) const
{
    if (id.isEmpty())
        return {};
    quint32 version = 0;
    try {
        version = m_bridge->face_version(toRust(id.toUtf8()));
    } catch (const rust::Error &) {
        // As in imageSource().
    }
    return u"image://asset/face/%1/%2"_s.arg(id, QString::number(version));
}

QUrl PhotoLibrary::videoUrl(qint64 key, bool original) const
{
    try {
        return QUrl(toQString(m_bridge->video_url(key, original)));
    } catch (const rust::Error &error) {
        qWarning("No video for asset %lld: %s", key, error.what());
        return {};
    }
}

void PhotoLibrary::lookForOriginal(const QUrl &video)
{
    askLibrary(
        this, this, [address = video.toString().toUtf8()](const elea::bridge::Library &library) {
            return library.stands_in_for_original(toRust(address));
        },
        [video](PhotoLibrary *library, bool found) {
            if (found)
                emit library->originalFound(video);
        });
}

QUrl PhotoLibrary::liveVideoUrl(qint64 key) const
{
    try {
        return QUrl(toQString(m_bridge->live_video_url(key)));
    } catch (const rust::Error &error) {
        qWarning("No motion for asset %lld: %s", key, error.what());
        return {};
    }
}

QString PhotoLibrary::mapTiles(qreal devicePixelRatio) const
{
    try {
        return toQString(m_bridge->map_tiles_url(ContentSearch::language().toStdString(), devicePixelRatio > 1));
    } catch (const rust::Error &error) {
        qWarning("No tiles for the map: %s", error.what());
        return {};
    }
}

QThreadPool &PhotoLibrary::workers()
{
    return m_pool;
}

QThreadPool &PhotoLibrary::longWorker()
{
    return m_longWorker;
}

bool PhotoLibrary::signedIn() const
{
    return m_account.signed_in;
}

QString PhotoLibrary::server() const
{
    return toQString(m_account.server);
}

QString PhotoLibrary::userName() const
{
    return toQString(m_account.user_name);
}

PhotoLibrary::Backend PhotoLibrary::backend() const
{
    return m_account.kind == elea::bridge::ServerKind::Elea ? Backend::Elea : Backend::Immich;
}

bool PhotoLibrary::expired() const
{
    return m_account.expired;
}

QString PhotoLibrary::login() const
{
    return toQString(m_account.login);
}

bool PhotoLibrary::readOnly() const
{
    return m_account.read_only;
}

bool PhotoLibrary::keepsTrash() const
{
    return m_account.keeps_trash;
}

bool PhotoLibrary::drawsDetail() const
{
    return m_account.editing >= 1;
}

bool PhotoLibrary::drawsGrain() const
{
    return m_account.editing >= 2;
}

bool PhotoLibrary::drawsPerspective() const
{
    return m_account.draws_perspective;
}

QString PhotoLibrary::avatarColor() const
{
    return toQString(m_account.avatar_color);
}

QString PhotoLibrary::picture() const
{
    return toQString(m_account.picture);
}

bool PhotoLibrary::signingIn() const
{
    return m_signingIn;
}

bool PhotoLibrary::signingOut() const
{
    return m_signingOut;
}

QUrl PhotoLibrary::browserPage() const
{
    return m_browserPage;
}

bool PhotoLibrary::hasSharedLibrary() const
{
    try {
        return m_bridge->has_shared_library();
    } catch (const rust::Error &) {
        // As in albums().
        return false;
    }
}

PhotoLibrary::LibraryFilter PhotoLibrary::libraryFilter() const
{
    switch (m_bridge->library_filter()) {
    case elea::bridge::LibraryFilter::Personal:
        return LibraryFilter::Personal;
    case elea::bridge::LibraryFilter::Shared:
        return LibraryFilter::Shared;
    default:
        return LibraryFilter::All;
    }
}

void PhotoLibrary::setLibraryFilter(LibraryFilter filter)
{
    if (filter == libraryFilter())
        return;
    m_bridge->set_library_filter(filter == LibraryFilter::Personal ? elea::bridge::LibraryFilter::Personal
                                     : filter == LibraryFilter::Shared ? elea::bridge::LibraryFilter::Shared
                                                                       : elea::bridge::LibraryFilter::All);
    emit libraryFilterChanged();
}

bool PhotoLibrary::refreshing() const
{
    return m_refreshing;
}

PhotoLibrary::Problem PhotoLibrary::problem() const
{
    return m_problem;
}

QString PhotoLibrary::problemDetails() const
{
    return m_problemDetails;
}

QStringList PhotoLibrary::aboutAlbum(const elea::bridge::AlbumSummary &album)
{
    QStringList about;
    // First, as a card cuts the line off.
    if (album.lacks_criteria)
        about.append(tr("Check the criteria"));
    if (!album.owner.empty())
        about.append(tr("Shared by %1").arg(toQString(album.owner)));
    else if (album.members > 0)
        about.append(tr("Shared with %Ln person(s)", nullptr, int(album.members)));
    else if (album.shared)
        about.append(tr("Shared"));
    return about;
}

QVariantList PhotoLibrary::albums() const
{
    QVariantList result;
    try {
        for (const auto &album : m_bridge->albums()) {
            const auto date = [](bool known, qint64 seconds) {
                return known ? QVariant(QDateTime::fromSecsSinceEpoch(seconds, QTimeZone::UTC).date()) : QVariant();
            };
            const bool viewer = album.role == elea::bridge::AlbumRole::Viewer;
            result.append(QVariantMap{{u"id"_s, toQString(album.id)},
                                      {u"name"_s, toQString(album.name)},
                                      {u"count"_s, album.count},
                                      {u"cover"_s, qint64(album.cover)},
                                      {u"coverChosen"_s, album.cover_chosen},
                                      {u"start"_s, date(album.has_start, album.start)},
                                      {u"end"_s, date(album.has_end, album.end)},
                                      {u"about"_s, aboutAlbum(album)},
                                      {u"takesPhotos"_s, !viewer && !album.smart},
                                      {u"smart"_s, album.smart},
                                      {u"members"_s, album.members},
                                      {u"own"_s, album.role == elea::bridge::AlbumRole::Owner},
                                      {u"viewer"_s, viewer},
                                      {u"read"_s, album.read}});
        }
    } catch (const rust::Error &) {
        // The store is unreadable; the list stays empty until the next change.
    }
    return result;
}

QVariantList PhotoLibrary::people() const
{
    return m_people;
}

void PhotoLibrary::readPeople()
{
    m_peopleStale = m_readingPeople;
    if (m_readingPeople)
        return;
    m_readingPeople = true;
    m_readers.start([this] {
        QVariantList people;
        try {
            for (const auto &person : m_bridge->people()) {
                QVariantMap entry = toVariant(person);
                entry.insert(u"coverVersion"_s, m_bridge->face_version(person.cover));
                people.append(entry);
            }
        } catch (const rust::Error &) {
            // As in albums().
        }
        QMetaObject::invokeMethod(this, [this, people = std::move(people)] {
            m_readingPeople = false;
            if (m_peopleStale)
                readPeople();
            if (people == m_people)
                return;
            m_people = people;
            emit peopleChanged();
        }, Qt::QueuedConnection);
    });
}

QVariantList PhotoLibrary::collections() const
{
    return m_collections;
}

PhotoLibrary::Collections PhotoLibrary::collectionsState() const
{
    return m_collectionsState;
}

bool PhotoLibrary::collectionsComplete() const
{
    return m_collectionsComplete;
}

bool PhotoLibrary::recognises() const
{
    return m_recognises;
}

QVariantList PhotoLibrary::collectionChoices()
{
    return ::collectionChoices();
}

void PhotoLibrary::readCollections()
{
    m_collectionsStale = m_readingCollections;
    if (m_readingCollections)
        return;
    m_readingCollections = true;
    m_readers.start([this] {
        // What was there stays when the store is unreadable.
        std::optional<elea::bridge::Collections> read;
        try {
            read = m_bridge->collections();
        } catch (const rust::Error &) {
            // The next change reads them again.
        }
        QMetaObject::invokeMethod(this, [this, read = std::move(read)] {
            m_readingCollections = false;
            if (m_collectionsStale)
                readCollections();
            if (read)
                setCollections(*read);
        }, Qt::QueuedConnection);
    });
}

void PhotoLibrary::setCollections(const elea::bridge::Collections &read)
{
    const Collections state = toState(read.state);
    QVariantList collections;
    for (const auto &collection : read.all) {
        const QString id = toQString(collection.id);
        collections.append(QVariantMap{{u"id"_s, id},
                                       {u"name"_s, collectionName(id)},
                                       {u"group"_s, QVariant::fromValue(collectionGroup(id))},
                                       {u"count"_s, collection.count},
                                       {u"cover"_s, imageSource(collection.cover, u"large"_s)}});
    }
    if (m_recognises != read.tells_contents) {
        m_recognises = read.tells_contents;
        emit recognisesChanged();
    }
    if (state == m_collectionsState && read.complete == m_collectionsComplete && collections == m_collections)
        return;
    m_collectionsState = state;
    m_collectionsComplete = read.complete;
    m_collections = collections;
    emit collectionsChanged();
}

QVariantList PhotoLibrary::pins() const
{
    return m_pins;
}

bool PhotoLibrary::offersPins() const
{
    return m_offersPins;
}

void PhotoLibrary::readPins()
{
    try {
        setPins(m_bridge->pins());
    } catch (const rust::Error &) {
        // The next change reads them again.
    }
}

void PhotoLibrary::setPins(const elea::bridge::Pins &read)
{
    QVariantList pins;
    for (const auto &pin : read.all)
        pins.append(QVariantMap{{u"kind"_s, QVariant::fromValue(PinKind(pin.kind))}, {u"id"_s, toQString(pin.id)}});
    if (read.offered == m_offersPins && pins == m_pins)
        return;
    m_offersPins = read.offered;
    m_pins = pins;
    emit pinsChanged();
}

QVariantList PhotoLibrary::places() const
{
    QVariantList result;
    try {
        for (const auto &place : m_bridge->places(namesInGerman())) {
            const QString code = toQString(place.country_code);
            const QString country = code.isEmpty() ? toQString(place.country) : countryName(code);
            QStringList areas = namesOf(place.region_names) + QStringList{country};
            if (!code.isEmpty())
                areas += {countryName(code, QLocale::English), countryName(code, QLocale::German)};
            QVariantMap fields{{u"city"_s, toQString(place.city)},
                               {u"name"_s, toQString(place.name)},
                               {u"country"_s, country},
                               {u"cityNames"_s, namesOf(place.city_names)},
                               {u"areaNames"_s, areas},
                               {u"count"_s, place.count},
                               {u"cover"_s, qint64(place.cover)}};
            if (place.has_location) {
                fields.insert(u"latitude"_s, place.latitude);
                fields.insert(u"longitude"_s, place.longitude);
            }
            result.append(fields);
        }
    } catch (const rust::Error &) {
        // As in albums().
    }
    const QCollator collator;
    std::ranges::sort(result, [&](const QVariant &one, const QVariant &other) {
        const QVariantMap first = one.toMap();
        const QVariantMap second = other.toMap();
        const int more = first.value(u"count"_s).toInt() - second.value(u"count"_s).toInt();
        return more == 0 ? collator.compare(first.value(u"name"_s).toString(), second.value(u"name"_s).toString()) < 0 : more > 0;
    });
    return result;
}

QVariantList PhotoLibrary::memories() const
{
    QVariantList result;
    try {
        for (const auto &memory : m_bridge->memories()) {
            const MemoryKind kind = memory.kind == elea::bridge::MemoryKind::OnThisDay ? MemoryKind::OnThisDay
                : memory.kind == elea::bridge::MemoryKind::Birthday                    ? MemoryKind::Birthday
                                                                                         : MemoryKind::Other;
            result.append(QVariantMap{{u"id"_s, toQString(memory.id)},
                                      {u"kind"_s, QVariant::fromValue(kind)},
                                      {u"year"_s, memory.year},
                                      {u"days"_s, memoryDays(memory.shown_from, memory.shown_at, memory.year)},
                                      {u"personName"_s, toQString(memory.person_name)},
                                      {u"count"_s, memory.count},
                                      {u"cover"_s, qint64(memory.cover)}});
        }
    } catch (const rust::Error &) {
        // As in albums().
    }
    return result;
}

QVariantList PhotoLibrary::notices() const
{
    return m_notices;
}

int PhotoLibrary::unseenNotices() const
{
    return m_unseenNotices;
}

bool PhotoLibrary::noticeSettingsKnown() const
{
    return m_noticeSettingsKnown;
}

bool PhotoLibrary::trashNotices() const
{
    return m_trashNotices;
}

bool PhotoLibrary::savingNotices() const
{
    return m_noticeCalls > 0;
}

int PhotoLibrary::pendingChanges() const
{
    return m_pendingChanges;
}

PhotoLibrary::Problem PhotoLibrary::queueProblem() const
{
    return m_queueProblem;
}

void PhotoLibrary::setFavorite(const QList<qint64> &keys, bool favorite)
{
    report(m_bridge->set_favorite(toRust(toKeys(keys)), favorite));
}

void PhotoLibrary::setArchived(const QList<qint64> &keys, bool archived)
{
    report(m_bridge->set_archived(toRust(toKeys(keys)), archived));
}

void PhotoLibrary::trash(const QList<qint64> &keys)
{
    report(m_bridge->trash(toRust(toKeys(keys))));
}

void PhotoLibrary::restore(const QList<qint64> &keys)
{
    report(m_bridge->restore(toRust(toKeys(keys))));
}

void PhotoLibrary::deletePermanently(const QList<qint64> &keys)
{
    report(m_bridge->delete_permanently(toRust(toKeys(keys))));
}

void PhotoLibrary::emptyTrash()
{
    report(m_bridge->empty_trash());
}

QString PhotoLibrary::createAlbum(const QString &name)
{
    const auto created = m_bridge->create_album(toRust(name.toUtf8()));
    if (created.error != elea::bridge::ErrorKind::None)
        emit changeFailed(toProblem(created.error), toQString(created.message));
    return toQString(created.id);
}

void PhotoLibrary::renameAlbum(const QString &albumId, const QString &name)
{
    report(m_bridge->rename_album(toRust(albumId.toUtf8()), toRust(name.toUtf8())));
}

bool PhotoLibrary::deleteAlbum(const QString &albumId)
{
    return report(m_bridge->delete_album(toRust(albumId.toUtf8())));
}

void PhotoLibrary::addToAlbum(const QString &albumId, const QList<qint64> &keys)
{
    reportFiled(albumId, true, m_bridge->add_to_album(toRust(albumId.toUtf8()), toRust(toKeys(keys))));
}

void PhotoLibrary::removeFromAlbum(const QString &albumId, const QList<qint64> &keys)
{
    reportFiled(albumId, false, m_bridge->remove_from_album(toRust(albumId.toUtf8()), toRust(toKeys(keys))));
}

void PhotoLibrary::undoInAlbum(const QString &undo)
{
    report(m_bridge->undo_in_album(toRust(undo.toUtf8())));
}

bool PhotoLibrary::setAlbumCover(const QString &albumId, qint64 key)
{
    return report(m_bridge->set_album_cover(toRust(albumId.toUtf8()), key));
}

void PhotoLibrary::setPinned(const QVariantMap &pin, bool pinned)
{
    report(m_bridge->set_pinned(toPin(pin), pinned));
}

void PhotoLibrary::movePin(const QVariantMap &pin, const QVariantMap &before)
{
    std::vector<elea::bridge::Pin> next;
    if (!before.isEmpty())
        next.push_back(toPin(before));
    report(m_bridge->move_pin(toPin(pin), rust::Slice<const elea::bridge::Pin>(next.data(), next.size())));
}

void PhotoLibrary::setAlbumOrder(const QString &albumId, AlbumOrder order)
{
    using Order = elea::bridge::AlbumOrder;
    report(m_bridge->set_album_order(toRust(albumId.toUtf8()), order == AlbumOrder::Oldest ? Order::Oldest
                                         : order == AlbumOrder::Newest                     ? Order::Newest
                                                                                           : Order::Added));
}

void PhotoLibrary::setDescription(qint64 key, const QString &description)
{
    report(m_bridge->set_description(key, toRust(description.toUtf8())));
}

QVariant PhotoLibrary::turn(const QList<qint64> &keys, int quarters)
{
    return reportEdited(m_bridge->turn(toRust(toKeys(keys)), std::uint8_t(quarters)));
}

QVariant PhotoLibrary::resetEdits(const QList<qint64> &keys)
{
    return reportEdited(m_bridge->reset_edits(toRust(toKeys(keys))));
}

QVariant PhotoLibrary::copyColour(qint64 key)
{
    try {
        return m_bridge->copy_colour_of(key);
    } catch (const rust::Error &error) {
        emit changeFailed(Problem::Other, QString::fromUtf8(error.what()));
        return {};
    }
}

bool PhotoLibrary::hasCopiedColour() const
{
    return m_bridge->has_copied_colour();
}

QVariant PhotoLibrary::pasteColour(const QList<qint64> &keys)
{
    return reportEdited(m_bridge->paste_colour_into(toRust(toKeys(keys))));
}

void PhotoLibrary::undoEdits(const QString &undo)
{
    report(m_bridge->undo_edits(toRust(undo.toUtf8())));
}

QVariant PhotoLibrary::contents(qint64 key) const
{
    try {
        return contentsOf(m_bridge->contents(key));
    } catch (const rust::Error &) {
        // The photo went away, and with it what shows it.
        return {};
    }
}

QVariant PhotoLibrary::contentsOf(const elea::bridge::PhotoContents &contents)
{
    if (!contents.known)
        return {};
    QVariantList shown;
    for (const elea::bridge::PhotoContent content : contents.all)
        shown.append(int(content));
    return shown;
}

QVariant PhotoLibrary::contentOf(const QString &collection)
{
    const std::optional<Content> content = collectionContent(collection);
    return content ? QVariant(int(*content)) : QVariant();
}

QString PhotoLibrary::contentName(Content content)
{
    return ::contentName(content);
}

QVariant PhotoLibrary::denyContent(const QList<qint64> &keys, Content content)
{
    return reportEdited(m_bridge->deny_content(toRust(toKeys(keys)), toBridge(content)));
}

QVariant PhotoLibrary::recognise(qint64 key, const QList<int> &contents)
{
    std::vector<elea::bridge::PhotoContent> shows;
    for (const int content : contents)
        shows.push_back(toBridge(Content(content)));
    return reportEdited(m_bridge->recognise(key, rust::Slice<const elea::bridge::PhotoContent>(shows.data(), shows.size())));
}

void PhotoLibrary::undoContents(const QString &undo)
{
    report(m_bridge->undo_contents(toRust(undo.toUtf8())));
}

QVariantMap PhotoLibrary::originals(qint64 key) const
{
    elea::bridge::Originals found{};
    try {
        found = m_bridge->originals(key);
    } catch (const rust::Error &) {
        // The photo went away, and with it what shows it.
        return {};
    }
    QStringList sizes;
    const QByteArray untouched = toQString(found.untouched).toUtf8();
    if (!untouched.isEmpty() && QImageReader::supportedMimeTypes().contains(untouched))
        sizes << u"untouched"_s;
    const bool isOriginal = !sizes.isEmpty() || untouched.isEmpty();
    if (found.unedited)
        sizes << u"unedited"_s;
    return {{u"sizes"_s, sizes}, {u"isOriginal"_s, isOriginal}, {u"map"_s, toQMatrix(found.map)}};
}

void PhotoLibrary::setKeyPhoto(qint64 key)
{
    report(m_bridge->set_key_photo(key));
}

void PhotoLibrary::moveToLibrary(const QList<qint64> &keys, bool shared)
{
    const auto result = m_bridge->move_to_library(toRust(toKeys(keys)), shared);
    if (result.error != elea::bridge::ErrorKind::None)
        emit changeFailed(toProblem(result.error), toQString(result.message));
    else if (!result.keys.empty())
        emit moved(toList(result.keys), shared, result.reversible);
}

QVariantMap PhotoLibrary::whereabouts(const QList<qint64> &keys) const
{
    elea::bridge::Whereabouts place{};
    try {
        place = m_bridge->whereabouts(toRust(toKeys(keys)));
    } catch (const rust::Error &) {
        // The store is unreadable or nobody is signed in; there is nothing to move.
    }
    return {{u"personal"_s, place.personal}, {u"shared"_s, place.shared}, {u"others"_s, place.others}};
}

void PhotoLibrary::markNoticeSeen(const QString &id)
{
    saveNotices([this, id = id.toUtf8()] { return m_bridge->mark_notice_seen(toRust(id)); });
}

void PhotoLibrary::retireDevice(const QString &id, const QString &name)
{
    saveNotices([this, id = id.toUtf8()] { return m_bridge->retire_device(toRust(id)); },
                [this, name] { emit deviceRetired(name); });
}

void PhotoLibrary::setTrashNotices(bool on)
{
    saveNotices([this, on] { return m_bridge->set_trash_notices(on); });
}

void PhotoLibrary::saveNotices(std::function<elea::bridge::Outcome()> call, std::function<void()> done)
{
    if (m_noticeCalls++ == 0)
        emit savingNoticesChanged();
    m_pool.start([this, call = std::move(call), done = std::move(done)] {
        auto outcome = call();
        QMetaObject::invokeMethod(this, [this, done, outcome = std::move(outcome)] {
            if (--m_noticeCalls == 0)
                emit savingNoticesChanged();
            const bool saved = report(outcome);
            readNotices();
            if (saved)
                done();
        }, Qt::QueuedConnection);
    });
}

void PhotoLibrary::readNotices()
{
    QVariantList notices;
    int unseen = 0;
    bool known = false;
    bool trashed = false;
    try {
        const auto read = m_bridge->notices();
        const QLocale locale;
        for (const auto &alert : read.alerts)
            notices.append(Alerts::entry(alert));
        for (const auto &album : read.albums)
            notices.append(Alerts::entry(album));
        for (const auto &notice : read.entries) {
            QStringList names;
            for (const auto &name : notice.trashed_by)
                names.append(toQString(name));
            notices.append(QVariantMap{{u"id"_s, toQString(notice.id)},
                                       {u"names"_s, locale.createSeparatedList(names)},
                                       {u"people"_s, int(names.size())},
                                       {u"updatedAt"_s, QDateTime::fromSecsSinceEpoch(notice.updated_at)},
                                       {u"seen"_s, notice.seen},
                                       {u"count"_s, notice.count},
                                       {u"deleted"_s, notice.deleted},
                                       {u"keys"_s, toList(notice.trashed)},
                                       {u"previews"_s, toList(notice.previews)}});
        }
        unseen = int(read.unseen);
        known = read.settings_known;
        trashed = read.trashed;
    } catch (const rust::Error &) {
        // The store is unreadable; there are no notices to show until the next change.
    }
    if (notices == m_notices && unseen == m_unseenNotices && known == m_noticeSettingsKnown && trashed == m_trashNotices)
        return;
    m_notices = notices;
    m_unseenNotices = unseen;
    m_noticeSettingsKnown = known;
    m_trashNotices = trashed;
    emit noticesChanged();
}

bool PhotoLibrary::report(const elea::bridge::Outcome &outcome)
{
    if (outcome.error == elea::bridge::ErrorKind::None)
        return true;
    emit changeFailed(toProblem(outcome.error), toQString(outcome.message));
    return false;
}

QVariant PhotoLibrary::reportEdited(const elea::bridge::PhotosEdited &edited)
{
    if (edited.error == elea::bridge::ErrorKind::None)
        return QVariantMap{{u"count"_s, edited.count}, {u"undo"_s, toQString(edited.undo)}};
    emit changeFailed(toProblem(edited.error), toQString(edited.message));
    return {};
}

void PhotoLibrary::reportFiled(const QString &albumId, bool added, const elea::bridge::AlbumChanged &changed)
{
    if (changed.error != elea::bridge::ErrorKind::None) {
        emit changeFailed(toProblem(changed.error), toQString(changed.message));
        return;
    }
    const QVariantList known = albums();
    const auto album = std::ranges::find(known, albumId, [](const QVariant &entry) { return entry.toMap()[u"id"_s].toString(); });
    emit filed(album != known.end() ? album->toMap()[u"name"_s].toString() : QString(), added, int(changed.count), toQString(changed.undo));
}

void PhotoLibrary::readQueue()
{
    int pending = 0;
    Problem problem = Problem::None;
    try {
        const auto queue = m_bridge->queue();
        pending = int(queue.pending);
        problem = toProblem(queue.held_up);
    } catch (const rust::Error &) {
        // The store is unreadable; the queue counts as empty until the next change.
    }
    if (pending == m_pendingChanges && problem == m_queueProblem)
        return;
    m_pendingChanges = pending;
    m_queueProblem = problem;
    emit queueChanged();
}

void PhotoLibrary::signIn(const QString &server, const QString &apiKey, bool readOnly)
{
    startSignIn([this, server = server.trimmed().toUtf8(), key = apiKey.trimmed().toUtf8(), readOnly] {
        return m_bridge->sign_in(toRust(server), toRust(key), readOnly);
    });
}

void PhotoLibrary::signInElea(const QString &server, const QString &username, const QString &password)
{
    // The password is sent as typed; spaces may belong to it.
    startSignIn([this, server = server.trimmed().toUtf8(), username = username.trimmed().toUtf8(),
                 password = password.toUtf8(), device = deviceName()] {
        return m_bridge->sign_in_elea(toRust(server), toRust(username), toRust(password), toRust(device));
    });
}

void PhotoLibrary::signInWithBrowser(const QString &server)
{
    const QString name = QGuiApplication::applicationDisplayName();
    startSignIn([this, server = server.trimmed().toUtf8(), device = deviceName(),
                 done = tr("You can close this tab and return to %1.").arg(name).toUtf8(),
                 refused = tr("%1 isn’t waiting for this sign-in.").arg(name).toUtf8()] {
        const Opener opener(this);
        return m_bridge->sign_in_elea_with_browser(toRust(server), toRust(device), toRust(done), toRust(refused),
                                                   opener);
    });
}

void PhotoLibrary::cancelBrowserSignIn()
{
    if (m_browserPage.isEmpty())
        return;
    m_cancellingBrowserSignIn = true;
    m_bridge->cancel_browser_sign_in();
}

void PhotoLibrary::setBrowserPage(const QUrl &page)
{
    if (m_browserPage == page)
        return;
    m_browserPage = page;
    emit browserPageChanged();
}

void PhotoLibrary::startSignIn(std::function<elea::bridge::SignInResult()> call)
{
    if (m_signingIn || m_signingOut)
        return;
    m_signingIn = true;
    m_cancellingBrowserSignIn = false;
    emit signingInChanged();
    m_pool.start([this, call = std::move(call)] {
        auto result = call();
        QMetaObject::invokeMethod(this, [this, result = std::move(result)] {
            m_signingIn = false;
            setBrowserPage({});
            emit signingInChanged();
            if (result.error == elea::bridge::ErrorKind::None) {
                setProblem(Problem::None, {});
                setAccount(result.account);
                emit signInSucceeded();
            } else if (result.error != elea::bridge::ErrorKind::Cancelled || !m_cancellingBrowserSignIn) {
                emit signInFailed(toProblem(result.error), toQString(result.message));
            }
        }, Qt::QueuedConnection);
    });
}

void PhotoLibrary::signOut()
{
    if (m_signingIn || m_signingOut)
        return;
    m_signingOut = true;
    emit signingOutChanged();
    m_pool.start([this] {
        auto outcome = m_bridge->sign_out();
        QMetaObject::invokeMethod(this, [this, outcome = std::move(outcome)] {
            m_signingOut = false;
            emit signingOutChanged();
            if (outcome.error != elea::bridge::ErrorKind::None) {
                emit signOutFailed(toProblem(outcome.error), toQString(outcome.message));
            } else {
                setProblem(Problem::None, {});
                // The next account starts with both libraries.
                emit libraryFilterChanged();
            }
            setAccount(m_bridge->account());
        }, Qt::QueuedConnection);
    });
}

void PhotoLibrary::refresh()
{
    m_bridge->refresh();
}

QString PhotoLibrary::describeLive(Problem problem)
{
    if (problem == Problem::Offline)
        return tr("This needs the server, which can’t be reached right now.");
    return describe(problem);
}

QString PhotoLibrary::describe(Problem problem)
{
    switch (problem) {
    case Problem::None:
        return {};
    case Problem::Offline:
        return tr("The server can’t be reached right now. The library shows what was saved last time.");
    case Problem::InvalidAddress:
        return tr("This isn’t a server address. Enter it like https://photos.example.com.");
    case Problem::Unauthorized:
        return tr("The server rejected the API key. Create a new key in the Immich account settings.");
    case Problem::SignedOut:
        return tr("The server signed this computer out. Sign in again to continue; the library stays on this computer.");
    case Problem::UnsupportedServer:
        return tr("This Immich server is too old. %1 needs Immich 3.0 or later.").arg(QGuiApplication::applicationDisplayName());
    case Problem::ReadOnly:
        return tr("The account is read-only, so nothing was changed on the server.");
    case Problem::Keyring:
        return tr("The system keyring is locked or unavailable, so the sign-in can’t be stored.");
    case Problem::InvalidCredentials:
        return tr("The username or the password is wrong.");
    case Problem::TooManyAttempts:
        return tr("Too many failed attempts. Wait a few minutes, then try again.");
    case Problem::Tls:
        return tr("The server’s certificate isn’t trusted, or the server doesn’t use HTTPS at this address.");
    case Problem::AnotherServer:
        return tr("There is no %1 server at this address. Check it, and the port if it has one.").arg(QGuiApplication::applicationDisplayName());
    case Problem::AssetsGone:
        return tr("It no longer exists, or you no longer see it.");
    case Problem::AssetTrashed:
        return tr("Someone moved the photo to the trash in the meantime.");
    case Problem::NotStacked:
        return tr("This photo is no longer part of a stack.");
    case Problem::NotContributor:
        return tr("Only who added a photo to the shared library can delete it permanently.");
    case Problem::Unmovable:
        return tr("Nothing was moved: some of it is in the trash, gone, or was added to the shared library by someone else.");
    case Problem::NotMember:
        return tr("You are not in the shared library any more.");
    case Problem::SharedLibraryExists:
        return tr("This server has a shared library already. Ask a member to invite you.");
    case Problem::AlreadyMember:
        return tr("This person is already a member.");
    case Problem::AlreadyInvited:
        return tr("This person is already invited.");
    case Problem::UnknownUser:
        return tr("This account no longer exists.");
    case Problem::InvitationGone:
        return tr("This invitation is no longer open.");
    case Problem::PersonGone:
        return tr("This person no longer exists. They were merged with somebody, or no photo shows them any more.");
    case Problem::FacesGone:
        return tr("These faces are no longer in the photos, or already belong to somebody else.");
    case Problem::AnotherLibrary:
        return tr("People of the shared and of your personal library are kept apart.");
    case Problem::UndoGone:
        return tr("This can no longer be undone.");
    case Problem::PictureChanged:
        return tr("The photo looks different by now. Try again on the new picture.");
    case Problem::EditOutdated:
        return tr("The photo was changed elsewhere in the meantime, so your edit was not saved.");
    case Problem::PlaceTaken:
        return tr("There is a face at this place already.");
    case Problem::TooManyFaces:
        return tr("This photo has 100 frames already.");
    case Problem::FaceNotDrawn:
        return tr("Only frames somebody drew can be moved.");
    case Problem::NotAPhoto:
        return tr("Only photos can be turned.");
    case Problem::LaterEdit:
        return tr("A newer version of %1 edited this photo. Update this one to edit it further.").arg(QGuiApplication::applicationDisplayName());
    case Problem::InvalidEdit:
        return tr("These settings do not fit the photo.");
    case Problem::TooManyPresets:
        return tr("You have as many presets as there may be. Delete some in the web app first.");
    case Problem::TooManyPins:
        return tr("There are 100 pins already. Unpin something first.");
    case Problem::ImplausibleTime:
        return tr("Choose a time between 1800 and tomorrow.");
    case Problem::NoCaptureTime:
        return tr("Some items have no capture time to change.");
    case Problem::Unsupported:
        return tr("This server doesn’t offer that.");
    case Problem::Cancelled:
        return tr("The sign-in was cancelled in the browser.");
    case Problem::TimedOut:
        return tr("The browser didn’t answer in time. Try again.");
    case Problem::SearchUnavailable:
        return tr("Smart search is turned off on the server or isn’t ready yet. An admin can check it in the administration of the web app.");
    case Problem::AlbumGone:
        return tr("This album no longer exists, or is no longer shared with you.");
    case Problem::AlbumForbidden:
        return tr("This album belongs to somebody else, who decides what you can do in it.");
    case Problem::AlbumEntryForbidden:
        return tr("Only the album’s owner and whoever added a photo can take it out.");
    case Problem::SmartAlbum:
        return tr("A smart album fills itself; nothing can be added to it or taken out by hand.");
    case Problem::NotAlbumMember:
        return tr("The album is not shared with this person any more.");
    case Problem::AlbumNotShareable:
        return tr("This album leaves people or places out, so it can’t be shared.");
    case Problem::LinkGone:
        return tr("This link no longer exists.");
    case Problem::LinkExpiryPast:
        return tr("Choose today or a later day.");
    case Problem::FuturePhotosNotAccepted:
        return tr("Others see this album, and first you have to accept that they see whatever it shows later.");
    case Problem::CriteriaGone:
        return tr("A person, place or album among the criteria no longer exists or is no longer yours to see. Choose others.");
    case Problem::NotInAlbum:
        return tr("This photo is not in the album any more.");
    case Problem::DownloadsForbidden:
        return tr("This album doesn’t allow downloads of what others added.");
    case Problem::Other:
        break;
    }
    return tr("Something went wrong.");
}

void PhotoLibrary::deliver(elea::bridge::EventKind kind, elea::bridge::ErrorKind error, const QString &message,
                           int count, const QString &album)
{
    using elea::bridge::EventKind;
    switch (kind) {
    case EventKind::Changed:
        // Who left the shared library has no button any more to take the choice back.
        if (libraryFilter() != LibraryFilter::All && !hasSharedLibrary())
            setLibraryFilter(LibraryFilter::All);
        emit changed();
        readPeople();
        readCollections();
        readPins();
        // What the notices show of the trash follows the store.
        readNotices();
        break;
    case EventKind::RefreshStarted:
        m_refreshing = true;
        emit refreshingChanged();
        break;
    case EventKind::RefreshFinished:
        m_refreshing = false;
        emit refreshingChanged();
        setProblem(Problem::None, {});
        break;
    case EventKind::RefreshFailed:
        m_refreshing = false;
        emit refreshingChanged();
        setProblem(toProblem(error), message);
        break;
    case EventKind::AccountChanged:
        setAccount(m_bridge->account());
        break;
    case EventKind::QueueChanged:
        readQueue();
        break;
    case EventKind::ChangeFailed:
        emit changeFailed(toProblem(error), message);
        break;
    case EventKind::LeftOut:
        emit photosLeftOut(count);
        break;
    case EventKind::NoticesChanged:
        readNotices();
        break;
    case EventKind::SharingChanged:
        emit sharingChanged();
        break;
    case EventKind::PresetsChanged:
        emit presetsChanged();
        break;
    case EventKind::AlbumRead:
        emit albumRead(album, toProblem(error));
        break;
    }
}

void PhotoLibrary::setAccount(const elea::bridge::Account &account)
{
    const bool same = account.signed_in == m_account.signed_in && account.server == m_account.server
        && account.kind == m_account.kind && account.expired == m_account.expired
        && account.user_name == m_account.user_name && account.login == m_account.login
        && account.read_only == m_account.read_only && account.avatar_color == m_account.avatar_color
        && account.picture == m_account.picture && account.keeps_trash == m_account.keeps_trash
        && account.editing == m_account.editing;
    m_account = account;
    if (!same)
        emit accountChanged();
}

void PhotoLibrary::setProblem(Problem problem, const QString &details)
{
    if (problem == m_problem && details == m_problemDetails)
        return;
    m_problem = problem;
    m_problemDetails = details;
    emit problemChanged();
}
