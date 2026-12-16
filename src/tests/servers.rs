//! The servers.

use super::*;

#[test]
fn jellyfin() {
    let f = fake(|a| {
        let auth = &a.headers["authorization"];
        let p = a.path.as_str();
        if p.starts_with("/Users/AuthenticateByName") {
            let b: Value = serde_json::from_str(&a.body).unwrap();
            return if b["Pw"] == "right" {
                Answer::Json(json!({"AccessToken": "tok", "User": {"Id": "u1", "Name": "Me"}}))
            } else {
                Answer::Status(401)
            };
        }
        if p == "/QuickConnect/Initiate" {
            return Answer::Json(json!({"Code": "123456", "Secret": "shh"}));
        }
        if p == "/QuickConnect/Connect?secret=shh" {
            return Answer::Json(json!({"Authenticated": true}));
        }
        if p == "/Users/AuthenticateWithQuickConnect" {
            return Answer::Json(json!({"AccessToken": "qtok", "User": {"Id": "u1", "Name": "Me"}}));
        }
        if !auth.contains("Token=\"tok\"") {
            return Answer::Status(401);
        }
        let file = |id: &str, album: &str, n: i32| {
            json!({"Id": id, "Name": id, "Album": album, "ParentId": "p", "IndexNumber": n, "Artists": ["Writer"], "RunTimeTicks": 600_000_000i64,
                "UserData": {"PlaybackPositionTicks": 300_000_000i64}, "MediaSources": [{"Size": 5000, "Container": "mp3"}],
                "Chapters": [{"Name": "One", "StartPositionTicks": 0}, {"Name": "Two", "StartPositionTicks": 200_000_000i64}]})
        };
        if p.contains("IncludeItemTypes=AudioBook") {
            return Answer::Json(
                json!({"Items": [file("a1", "Long Book", 1), file("a2", "Long Book", 2), file("solo", "", 1)]}),
            );
        }
        if p.starts_with("/Items/solo?") {
            return Answer::Json(file("solo", "", 1));
        }
        if p.starts_with("/Sessions/") {
            return Answer::Json(Value::Null);
        }
        Answer::Status(404)
    });
    let sign = |pw: &str| Server::sign_in(&joins(Brand::Jellyfin, &f.url, pw), "k", "", &Trust::default());
    assert_eq!(sign("wrong").unwrap_err(), "That name or password isn't right.");
    let s = Server::new(sign("right").unwrap(), &Trust::default());
    let (url, q) = Server::quick_start(&joins(Brand::Jellyfin, &f.url, ""), "k", &Trust::default()).unwrap();
    assert_eq!(q.code, "123456");
    assert_eq!(Server::quick_poll(&url, "k", &q, &Trust::default()).unwrap().unwrap().token, "qtok");

    let books = s.items(Kind::Book).unwrap();
    assert_eq!(books.len(), 2, "two files of one book are one book");
    assert_eq!((books[0].title.as_str(), books[0].secs, books[0].size), ("Long Book", 120.0, 10000));
    assert_eq!(books[1].at, 30.0);
    let d = s.detail(&books[0]).unwrap();
    assert_eq!(d.tracks.iter().map(|t| t.start).collect::<Vec<_>>(), [0.0, 60.0]);
    assert_eq!(d.find(75.0), (1, 15.0));
    assert_eq!(d.at, Some(90.0), "half way into the second file");
    assert_eq!(s.detail(&books[1]).unwrap().chapters[1].start, 20.0);

    s.report(&books[0], &d, 75.0, Report::Going).unwrap();
    let log = f.log.lock().unwrap();
    let (_, path, body) = log.last().unwrap();
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(path, "/Sessions/Playing/Progress");
    assert_eq!((body["ItemId"].as_str(), body["PositionTicks"].as_i64()), (Some("a2"), Some(150_000_000)));
}

#[test]
fn audiobookshelf() {
    let f = fake(|a| {
        let auth = a.headers.get("authorization").cloned().unwrap_or_default();
        match a.path.as_str() {
            "/login" => {
                return Answer::Json(
                    json!({"user": {"id": "u", "accessToken": "old", "refreshToken": "r1", "token": "legacy"}}),
                )
            }
            "/auth/refresh" if a.headers["x-refresh-token"] == "r1" => {
                return Answer::Json(json!({"user": {"accessToken": "new", "refreshToken": "r2"}}))
            }
            _ if auth != "Bearer new" => return Answer::Status(401),
            "/api/me" => {
                return Answer::Json(
                    json!({"mediaProgress": [{"libraryItemId": "b1", "currentTime": 42.5, "isFinished": false, "episodeId": null}]}),
                )
            }
            "/api/libraries" => {
                return Answer::Json(
                    json!({"libraries": [{"id": "l1", "mediaType": "book"}, {"id": "l2", "mediaType": "podcast"}]}),
                )
            }
            _ => {}
        }
        if a.path.starts_with("/api/libraries/l1/items") {
            return Answer::Json(json!({"results": [
                {"id": "b1", "media": {"duration": 90.0, "size": 777, "metadata": {"title": "T", "authorName": "W", "narratorName": "N"}}},
                {"id": "ebook", "media": {"duration": 0, "metadata": {"title": "E"}}}]}));
        }
        if a.path.starts_with("/api/items/b1?") {
            return Answer::Json(json!({"media": {"metadata": {"description": "<p>Sea &amp; salt</p>"},
                "tracks": [{"contentUrl": "/api/items/b1/file/9", "duration": 90.0, "title": "f.m4b", "mimeType": "audio/mp4", "metadata": {"size": 777}}],
                "chapters": [{"title": "One", "start": 0}, {"title": "Two", "start": 45.5}]}}));
        }
        if a.path == "/api/me/progress/b1" && a.method == "PATCH" {
            return Answer::Json(Value::Null);
        }
        Answer::Status(404)
    });
    let mut s = Server::new(
        Server::sign_in(&joins(Brand::Audiobookshelf, &f.url, "pw"), "k", "", &Trust::default()).unwrap(),
        &Trust::default(),
    );
    assert_eq!(s.items(Kind::Book).unwrap_err(), SIGNED_OUT, "the token has run out");
    s.refresh().unwrap();
    assert_eq!(s.acc.extra, "r2");
    let b = s.items(Kind::Book).unwrap();
    assert_eq!(b.len(), 1, "ebooks are left out");
    assert_eq!((b[0].at, b[0].size, b[0].reader.as_str()), (42.5, 777, "N"));
    let d = s.detail(&b[0]).unwrap();
    assert_eq!((d.about.as_str(), d.tracks[0].ext.as_str(), d.chapters[1].start), ("Sea & salt", "m4a", 45.5));
    assert_eq!(s.file(&d.tracks[0]).url, format!("{}/api/items/b1/file/9", f.url));
    s.report(&b[0], &d, 45.0, Report::Paused).unwrap();
    let body: Value = serde_json::from_str(&f.log.lock().unwrap().last().unwrap().2).unwrap();
    assert_eq!(
        (body["currentTime"].as_f64(), body["progress"].as_f64(), body["isFinished"].as_bool()),
        (Some(45.0), Some(0.5), Some(false))
    );
}

#[test]
fn subsonic() {
    let f = fake(|a| {
        let ok = |v: Value| {
            let mut r = json!({"status": "ok"});
            r.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
            Answer::Json(json!({ "subsonic-response": r }))
        };
        // md5("sesame" + "c19b2d"), the example in the Subsonic documentation.
        if !a.path.contains("t=26719a1196d2a940705a59634eb18eab&s=c19b2d") {
            return Answer::Json(
                json!({"subsonic-response": {"status": "failed", "error": {"code": 40, "message": "Wrong username or password"}}}),
            );
        }
        let p = a.path.trim_start_matches("/rest/");
        if p.starts_with("getAlbumList2") {
            let from = if p.contains("offset=0&") { 0 } else { 500 };
            let n = if from == 0 { 500 } else { 3 };
            let albums: Vec<Value> = (from..from + n)
                .map(|i| json!({"id": format!("al-{i}"), "name": format!("Album {i}"), "artist": "X", "duration": 100}))
                .collect();
            return ok(json!({"albumList2": {"album": albums}}));
        }
        if p.starts_with("getAlbum.view?id=al-0&") {
            return ok(
                json!({"album": {"song": [{"id": "1", "title": "One", "artist": "X", "duration": 60, "size": 100, "suffix": "flac"}]}}),
            );
        }
        ok(json!({}))
    });
    let sign = |pw: &str| Server::sign_in(&joins(Brand::Subsonic, &f.url, pw), "k", "c19b2d", &Trust::default());
    assert_eq!(sign("wrong").unwrap_err(), "That name or password isn't right.");
    let acc = sign("sesame").unwrap();
    assert!(!serde_json::to_string(&acc).unwrap().contains("sesame"), "the password is never kept");
    let s = Server::new(acc, &Trust::default());
    let all = s.items(Kind::Album).unwrap();
    assert_eq!(all.len(), 503, "every page is read");
    let d = s.detail(&all[0]).unwrap();
    assert_eq!((d.tracks[0].ext.as_str(), d.tracks[0].size), ("flac", 100));
    assert!(s.file(&d.tracks[0]).url.contains("format=raw"));
}

#[test]
fn says_what_went_wrong() {
    let e =
        Server::sign_in(&joins(Brand::Jellyfin, "http://127.0.0.1:1", "b"), "k", "", &Trust::default()).unwrap_err();
    assert_eq!(e, "Can't reach the server.");
    let f = fake(|_| Answer::File(b"<html>hello</html>".to_vec()));
    let e = Server::sign_in(&joins(Brand::Subsonic, &f.url, "b"), "k", "s", &Trust::default()).unwrap_err();
    assert_eq!(e, "That address didn't answer like a media server.");
    assert_eq!(tidy_url(" music.home/ "), ["https://music.home", "http://music.home"]);
}
