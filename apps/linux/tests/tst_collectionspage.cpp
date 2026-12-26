#include "photolibrary.h"
#include "recognition.h"

#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickWindow>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>
#include <QtQml/QQmlExtensionPlugin>

#include <algorithm>
#include <memory>

Q_IMPORT_QML_PLUGIN(EleaPlugin)

using namespace Qt::StringLiterals;

namespace {

using elea::bridge::CollectionsState;

elea::bridge::Collections collections(CollectionsState state, const QStringList &ids)
{
    elea::bridge::Collections collections{state, true, true, {}};
    for (const QString &id : ids)
        collections.all.push_back({rust::String(id.toStdString()), std::uint32_t(collections.all.size() + 1), -1});
    return collections;
}

const QStringList kEvery{u"recentlyAdded"_s, u"recentlyEdited"_s, u"takenByMe"_s, u"videos"_s,      u"livePhotos"_s,
                         u"selfies"_s,       u"panoramas"_s,      u"bursts"_s,    u"screenshots"_s, u"raw"_s};
using elea::bridge::PinKind;

elea::bridge::Pins pins(const QList<std::pair<PinKind, QString>> &all)
{
    elea::bridge::Pins pins{true, {}};
    for (const auto &[kind, id] : all)
        pins.all.push_back({kind, rust::String(id.toStdString())});
    return pins;
}

const QStringList kContents{u"documents"_s, u"receipts"_s, u"handwriting"_s, u"illustrations"_s, u"qrCodes"_s};

} // namespace

// The page of the collections, and the ways to it, on what the test has the library say.
class TestCollectionsPage : public QObject
{
    Q_OBJECT

private slots:
    void init()
    {
        QVERIFY(m_directory.isValid());
        m_library = std::make_unique<PhotoLibrary>(m_directory.filePath(u"data"_s), m_directory.filePath(u"cache"_s));
        // What it reads itself comes before what a test says.
        QTRY_COMPARE(m_library->collectionsState(), PhotoLibrary::Collections::Known);
        PhotoLibrary::setInstance(m_library.get());
        m_engine = std::make_unique<QQmlEngine>();
        m_window = std::make_unique<QQuickWindow>();
        m_window->resize(1000, 700);
        m_window->show();
        QVERIFY(QTest::qWaitForWindowExposed(m_window.get()));
    }

    void cleanup()
    {
        m_page.reset();
        m_window.reset();
        m_engine.reset();
        m_library.reset();
    }

    void showsWhatHoldsSomethingInItsGroup()
    {
        open(u"CollectionsPage { backTitle: 'Albums' }"_s);
        m_library->setCollections(collections(CollectionsState::Known, kEvery));
        QTRY_COMPARE(captions(), QStringList({u"Recently added"_s, u"Recently edited"_s, u"Taken by me"_s, u"Videos"_s,
                                              u"Live Photos"_s, u"Selfies"_s, u"Panoramas"_s, u"Bursts"_s,
                                              u"Screenshots"_s, u"RAW"_s}));
        QVERIFY(texts().contains(u"For you"_s) && texts().contains(u"Media types"_s));
        QVERIFY(texts().contains(u"4 item(s)"_s));

        m_library->setCollections(collections(CollectionsState::Known, {u"selfies"_s}));
        QTRY_COMPARE(captions(), QStringList{u"Selfies"_s});
        QVERIFY2(!texts().contains(u"For you"_s), "a group without any has no title");
    }

    void gathersWhatPhotosShowBetweenTheOtherGroups()
    {
        open(u"CollectionsPage { backTitle: 'Albums' }"_s);
        m_library->setCollections(collections(CollectionsState::Known, u"takenByMe raw"_s.split(u' ') + kContents));
        QTRY_COMPARE(captions(), QStringList({u"Taken by me"_s, u"Documents"_s, u"Receipts"_s, u"Handwriting"_s,
                                              u"Illustrations"_s, u"QR codes"_s, u"RAW"_s}));
        QVERIFY(texts().contains(u"Content"_s));
    }

    void saysHowFarRecognisingIs()
    {
        open(u"CollectionsPage { backTitle: 'Albums' }"_s);
        auto *recognition = m_page->findChild<Recognition *>();
        QVERIFY(recognition);
        using State = elea::bridge::RecognitionState;
        const auto say = [recognition](State contents, State codes) {
            recognition->setProgress({elea::bridge::ErrorKind::None, {}, true, {contents, 1, 5}, {codes, 2, 5}});
        };
        m_library->setCollections(collections(CollectionsState::Known, {}));
        say(State::Working, State::Working);
        QTRY_VERIFY2(texts().contains(u"Content"_s), "something may be found yet");
        QVERIFY(!texts().contains(u"No collections yet"_s));
        QVERIFY(texts().contains(u"QR codes: 2 of 5 photos looked at so far."_s));
        QCOMPARE(focused(), QString());

        say(State::Complete, State::Complete);
        QTRY_VERIFY(texts().contains(u"No collections yet"_s));
        QVERIFY(!texts().contains(u"Content"_s));
        m_library->setCollections(collections(CollectionsState::Known, {u"receipts"_s}));
        QTRY_VERIFY(texts().contains(u"Content"_s));
        QVERIFY(std::ranges::none_of(texts(), [](const QString &text) { return text.contains(u"looked at"_s); }));
    }

    void neverSaysNoneBeforeThatIsKnown()
    {
        open(u"CollectionsPage { backTitle: 'Albums'; refreshing: true }"_s);
        const auto isSaid = [this](const QString &text) { return texts().contains(text); };
        QTRY_VERIFY(isSaid(u"No collections yet"_s));

        m_library->setCollections(collections(CollectionsState::Incomplete, {}));
        QTRY_VERIFY(isSaid(u"Putting the collections together"_s));
        QVERIFY(!isSaid(u"No collections yet"_s) && !isSaid(u"Try Again"_s));

        m_page->setProperty("refreshing", false);
        m_page->setProperty("problem", int(PhotoLibrary::Problem::Offline));
        QTRY_VERIFY(isSaid(u"Try Again"_s));
        QVERIFY(std::ranges::any_of(texts(), [](const QString &text) { return text.startsWith(u"What belongs to them"_s); }));

        m_library->setCollections(collections(CollectionsState::Untold, {}));
        QTRY_VERIFY(isSaid(u"The server is too old for collections"_s));
        QVERIFY(!isSaid(u"Try Again"_s));
    }

    void movesWithTheArrowKeysThroughBothGroups()
    {
        open(u"CollectionsPage { backTitle: 'Albums' }"_s);
        m_library->setCollections(collections(CollectionsState::Known, kEvery));
        QTRY_COMPARE(captions().size(), 10);
        // Four in a row: three above, then four and three.
        QCOMPARE(m_page->property("columns").toInt(), 4);
        m_page->forceActiveFocus();
        QTRY_COMPARE(focused(), u"Recently added"_s);
        const auto press = [this](Qt::Key key) {
            QTest::keyClick(m_window.get(), key);
            return focused();
        };
        QCOMPARE(press(Qt::Key_Left), u"Recently added"_s);
        QCOMPARE(press(Qt::Key_Up), u"Recently added"_s);
        QCOMPARE(press(Qt::Key_Right), u"Recently edited"_s);
        QVERIFY(m_window->activeFocusItem()->property("visualFocus").toBool());
        QCOMPARE(press(Qt::Key_Right), u"Taken by me"_s);
        QCOMPARE(press(Qt::Key_Right), u"Videos"_s);
        QCOMPARE(press(Qt::Key_Right), u"Live Photos"_s);
        QCOMPARE(press(Qt::Key_Right), u"Selfies"_s);
        QCOMPARE(press(Qt::Key_Right), u"Panoramas"_s);
        QCOMPARE(press(Qt::Key_Down), u"RAW"_s);
        QCOMPARE(press(Qt::Key_Down), u"RAW"_s);
        QTRY_VERIFY(isInView(m_window->activeFocusItem()));
        QCOMPARE(press(Qt::Key_Up), u"Selfies"_s);
        QCOMPARE(press(Qt::Key_Right), u"Panoramas"_s);
        QCOMPARE(press(Qt::Key_Up), u"Taken by me"_s);
        QTRY_VERIFY(isInView(m_window->activeFocusItem()));

        // The cards are made anew.
        m_library->setCollections(collections(CollectionsState::Known, kEvery.mid(1)));
        QTRY_COMPARE(captions().size(), 9);
        QTRY_COMPARE(focused(), u"Taken by me"_s);
        QSignalSpy opened(m_page.get(), SIGNAL(opened(int, QString, QString)));
        QTest::keyClick(m_window.get(), Qt::Key_Return);
        QTRY_COMPARE(opened.count(), 1);
        QCOMPARE(opened[0].mid(1), QVariantList({u"takenByMe"_s, u"Taken by me"_s}));
        m_library->setCollections(collections(CollectionsState::Known, {u"raw"_s}));
        QTRY_COMPARE(focused(), u"RAW"_s);
    }

    void showsPinsAboveAsFarAsTheLibraryKnowsThem()
    {
        open(u"CollectionsPage { backTitle: 'Albums' }"_s);
        m_library->setCollections(collections(CollectionsState::Known, {u"raw"_s}));
        QTRY_COMPARE(captions(), QStringList{u"RAW"_s});
        QVERIFY2(!texts().contains(u"Pinned"_s), "for whoever pins nothing");
        m_library->setPins(pins({{PinKind::Collection, u"raw"_s}, {PinKind::Album, u"gone"_s}, {PinKind::Person, u"gone"_s},
                                 {PinKind::Favorites, {}}, {PinKind::Place, u"Nowhere"_s}, {PinKind::Collection, u"videos"_s},
                                 {PinKind::Places, {}}}));
        QTRY_COMPARE(captions(), QStringList({u"RAW"_s, u"Favorites"_s, u"Videos"_s, u"Places"_s, u"RAW"_s}));
        QVERIFY(texts().contains(u"Pinned"_s));
        QVERIFY2(texts().contains(u"0 item(s)"_s), "of the videos there are none");

        QSignalSpy opened(m_page.get(), SIGNAL(opened(int, QString, QString)));
        QSignalSpy places(m_page.get(), SIGNAL(placesRequested()));
        press(u"Videos"_s);
        QTRY_COMPARE(opened.count(), 1);
        QCOMPARE(opened.takeFirst().mid(1), QVariantList({u"videos"_s, u"Videos"_s}));
        press(u"Places"_s);
        QCOMPARE(places.count(), 1);
        QCOMPARE(opened.count(), 0);
    }

    void movesAndUnpinsFromTheMenu()
    {
        open(u"CollectionsPage { backTitle: 'Albums' }"_s);
        m_library->setCollections(collections(CollectionsState::Known, {u"raw"_s, u"selfies"_s}));
        QTRY_COMPARE(captions().size(), 2);
        m_page->forceActiveFocus();
        QTest::keyClick(m_window.get(), Qt::Key_F10, Qt::ShiftModifier);
        QVERIFY2(!menu()->property("visible").toBool(), "an older server has no pins");

        m_library->setPins(pins({{PinKind::Favorites, {}}, {PinKind::Collection, u"videos"_s}, {PinKind::Places, {}}}));
        QTRY_COMPARE(captions().size(), 5);
        const auto offered = [this](const QString &card) {
            menu()->setProperty("visible", false);
            press(card, Qt::RightButton);
            QStringList found;
            for (const QString &name : {u"Move forward"_s, u"Move back"_s, u"Unpin"_s, u"Pin to collections"_s}) {
                if (texts().contains(name))
                    found.append(name);
            }
            return found;
        };
        QTRY_COMPARE(offered(u"Favorites"_s), QStringList({u"Move back"_s, u"Unpin"_s}));
        QTRY_COMPARE(offered(u"Videos"_s), QStringList({u"Move forward"_s, u"Move back"_s, u"Unpin"_s}));
        QTRY_COMPARE(offered(u"Places"_s), QStringList({u"Move forward"_s, u"Unpin"_s}));
        QTRY_COMPARE(offered(u"Selfies"_s), QStringList{u"Pin to collections"_s});

        // Nobody is signed in here, which the library says of every change it is asked for.
        QSignalSpy refused(m_library.get(), &PhotoLibrary::changeFailed);
        for (const QString &name : {u"Move back"_s, u"Unpin"_s}) {
            QTRY_VERIFY(offered(u"Favorites"_s).contains(name));
            press(name);
            QTRY_COMPARE(refused.count(), 1);
            QCOMPARE(refused.takeFirst()[0].value<PhotoLibrary::Problem>(), PhotoLibrary::Problem::Other);
        }

        QTRY_VERIFY(offered(u"Videos"_s).contains(u"Move back"_s));
        press(u"Move back"_s);
        m_library->setPins(pins({{PinKind::Favorites, {}}, {PinKind::Places, {}}, {PinKind::Collection, u"videos"_s}}));
        QTRY_COMPARE(captions().value(2), u"Videos"_s);
        QTRY_COMPARE(focused(), u"Videos"_s);
        m_library->setPins(pins({{PinKind::Favorites, {}}, {PinKind::Collection, u"videos"_s}, {PinKind::Places, {}}}));
        QTRY_COMPARE(captions().value(1), u"Videos"_s);
        QTRY_VERIFY(offered(u"Videos"_s).contains(u"Unpin"_s));
        press(u"Unpin"_s);
        m_library->setPins(pins({{PinKind::Favorites, {}}, {PinKind::Places, {}}}));
        QTRY_COMPARE(captions().size(), 4);
        QTRY_COMPARE(focused(), u"Places"_s);
    }

    void leadsThereFromTheAlbums()
    {
        open(u"AlbumsPage { onElea: true }"_s);
        QTRY_VERIFY(texts().contains(u"Collections"_s));
        QVERIFY2(!texts().contains(u"Videos"_s) && !texts().contains(u"Recently added"_s), "they are among the collections");
        QSignalSpy requested(m_page.get(), SIGNAL(collectionsRequested()));
        press(u"Collections"_s);
        QCOMPARE(requested.count(), 1);

        QSignalSpy opened(m_page.get(), SIGNAL(opened(int, QString, QString)));
        for (const auto state : {CollectionsState::Incomplete, CollectionsState::Untold}) {
            m_library->setCollections(collections(state, {}));
            QTRY_VERIFY(texts().contains(u"Collections"_s) && texts().contains(u"Videos"_s));
            press(u"Recently added"_s);
            QTRY_COMPARE(opened.count(), 1);
            QCOMPARE(opened.takeFirst().mid(1), QVariantList({u"recentlyAdded"_s, u"Recently added"_s}));
        }
        // Immich says nothing of the others.
        m_page->setProperty("onElea", false);
        QTRY_VERIFY(!texts().contains(u"Collections"_s));
        QVERIFY(texts().contains(u"Videos"_s) && texts().contains(u"Recently added"_s));
    }

    void narrowsTheSearch()
    {
        open(u"SearchPage {}"_s);
        QSignalSpy opened(m_page.get(), SIGNAL(opened(int, QString, QString)));
        m_library->setCollections(collections(CollectionsState::Known, kEvery));
        m_page->forceActiveFocus();
        QTRY_VERIFY(m_window->activeFocusItem());
        type(u"self"_s);
        QTRY_COMPARE(captions(), QStringList{u"Selfies"_s});
        press(u"Selfies"_s);
        QTRY_COMPARE(opened.count(), 1);
        QCOMPARE(opened.takeFirst().mid(1), QVariantList({u"selfies"_s, u"Selfies"_s}));

        press(u"Search in a collection"_s);
        QTRY_VERIFY(texts().contains(u"Any collection"_s) && texts().contains(u"RAW"_s));
        QVERIFY(texts().contains(u"Receipts"_s));
        press(u"Panoramas"_s);
        QTRY_VERIFY(texts().contains(u"Photos matching “self” in Panoramas"_s));
        press(u"Photos matching “self” in Panoramas"_s);
        QTRY_COMPARE(opened.count(), 1);
        const QString narrowed = opened[0][1].toString();
        QVERIFY(narrowed != u"self"_s);
        QCOMPARE(opened.takeFirst()[2].toString(), u"“self” in Panoramas"_s);

        // A server that cannot do that is not asked to.
        m_library->setCollections(collections(CollectionsState::Untold, {}));
        QTRY_VERIFY(texts().contains(u"Photos matching “self”"_s));
        QVERIFY(!m_page->findChild<QQuickItem *>(u"collectionButton"_s)->isVisible());
        press(u"Photos matching “self”"_s);
        QTRY_COMPARE(opened.count(), 1);
        QCOMPARE(opened[0].mid(1), QVariantList({u"self"_s, u"“self”"_s}));
    }

private:
    void open(const QString &page)
    {
        QQmlComponent component(m_engine.get());
        component.setData("import Elea\n" + page.toUtf8(), {});
        m_page.reset(qobject_cast<QQuickItem *>(component.create()));
        QVERIFY2(m_page, qPrintable(component.errorString()));
        m_page->setSize({1000, 700});
        m_page->setParentItem(m_window->contentItem());
    }

    void type(const QString &text)
    {
        for (const QChar letter : text)
            QTest::keyClick(m_window.get(), letter.toLatin1());
    }

    QString focused() const
    {
        const QQuickItem *item = m_window->activeFocusItem();
        return item != nullptr ? item->property("caption").toString() : QString();
    }

    // Between the header and the dock.
    static bool isInView(const QQuickItem *item)
    {
        const QRectF place = item->mapRectToScene(item->boundingRect());
        return place.top() >= 76 && place.bottom() <= 700 - 60;
    }

    QList<QQuickItem *> visibleItems() const
    {
        QList<QQuickItem *> found;
        QList<QQuickItem *> open{m_window->contentItem()};
        while (!open.isEmpty()) {
            QQuickItem *item = open.takeLast();
            if (!item->isVisible())
                continue;
            found.append(item);
            open.append(item->childItems());
        }
        return found;
    }

    QStringList texts() const
    {
        QStringList found;
        for (const QQuickItem *item : visibleItems()) {
            const QString text = item->property("text").toString();
            if (!text.isEmpty())
                found.append(text);
        }
        return found;
    }

    // Of the cards, in the order they are in.
    QStringList captions() const
    {
        QList<QQuickItem *> cards = visibleItems();
        cards.removeIf([](const QQuickItem *item) { return !item->property("caption").isValid(); });
        std::ranges::sort(cards, {}, [](const QQuickItem *item) {
            const QPointF place = item->mapToScene({});
            return std::pair(place.y(), place.x());
        });
        QStringList found;
        for (const QQuickItem *card : cards)
            found.append(card->property("caption").toString());
        return found;
    }

    QObject *menu() const { return m_page->findChild<QObject *>(u"pinMenu"_s); }

    void press(const QString &name, Qt::MouseButton button = Qt::LeftButton)
    {
        QTest::qWait(50);
        for (QQuickItem *item : visibleItems()) {
            if (item->property("down").isValid()
                && (item->property("text").toString() == name || item->property("tip").toString() == name
                    || item->property("caption").toString() == name)) {
                const QPointF centre = item->mapToScene(QPointF(item->width() / 2, item->height() / 2));
                QTest::mouseClick(m_window.get(), button, {}, centre.toPoint());
                return;
            }
        }
        QFAIL(qPrintable(name + u" is not among "_s + texts().join(u'|')));
    }

    QTemporaryDir m_directory;
    std::unique_ptr<PhotoLibrary> m_library;
    std::unique_ptr<QQmlEngine> m_engine;
    std::unique_ptr<QQuickWindow> m_window;
    std::unique_ptr<QQuickItem> m_page;
};

QTEST_MAIN(TestCollectionsPage)
#include "tst_collectionspage.moc"
