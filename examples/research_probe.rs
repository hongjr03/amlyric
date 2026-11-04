//! Read-only route investigation. Never prints authentication tokens or lyric text.
#![allow(dead_code)]

#[path = "../src/auth.rs"]
mod auth;
#[path = "../src/catalog.rs"]
mod catalog;
#[path = "../src/smtc.rs"]
mod smtc;
#[path = "../src/store.rs"]
mod store;
#[path = "../src/ttml.rs"]
mod ttml;

use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn request(url: &str, dev: &str, user: &str) -> Result<(u16, Value), String> {
    request_with_header(url, dev, user, "media-user-token")
}

fn request_with_header(
    url: &str,
    dev: &str,
    user: &str,
    user_header: &str,
) -> Result<(u16, Value), String> {
    // Pass credentials through stdin, so they do not appear in process arguments.
    let escape = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    if [dev, user].iter().any(|s| s.contains(['\r', '\n'])) {
        return Err("Invalid credential format".into());
    }
    let config = format!(
        "header = \"Authorization: Bearer {}\"\nheader = \"{}: {}\"\nheader = \"Origin: https://music.apple.com\"\nheader = \"Referer: https://music.apple.com/\"\n",
        escape(dev),
        user_header,
        escape(user),
    );
    let mut child = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--max-time",
            "20",
            "--config",
            "-",
            "--write-out",
            "\n__STATUS__%{http_code}",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Cannot start curl")?;
    child
        .stdin
        .take()
        .ok_or("Missing curl stdin")?
        .write_all(config.as_bytes())
        .map_err(|_| "Cannot send curl configuration")?;
    let output = child
        .wait_with_output()
        .map_err(|_| "Cannot wait for curl")?;
    if !output.status.success() {
        return Err("curl transport failed".into());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, status) = text
        .rsplit_once("__STATUS__")
        .ok_or("Missing HTTP status")?;
    Ok((
        status.trim().parse().map_err(|_| "Invalid HTTP status")?,
        serde_json::from_str(body).unwrap_or(Value::Null),
    ))
}

fn ttml_summary(raw: &str) -> Value {
    use quick_xml::{Reader, events::Event};
    let mut reader = Reader::from_str(raw);
    let (mut paragraphs, mut spans, mut timed_spans) = (0, 0, 0);
    let mut timing = None;
    let mut errors = 0;
    let mut paragraph_texts = Vec::new();
    let mut paragraph_text: Option<String> = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) => {
                let name = e.local_name();
                if name.as_ref() == "p" {
                    paragraphs += 1;
                    paragraph_text = Some(String::new());
                }
                if name.as_ref() == "span" {
                    spans += 1;
                    if e.attributes().flatten().any(|a| a.key.as_ref() == "begin") {
                        timed_spans += 1;
                    }
                }
                for a in e.attributes().flatten() {
                    if a.key.as_ref() == "itunes:timing" {
                        timing = Some(a.value.into_owned());
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if let Some(text) = paragraph_text.as_mut() {
                    text.push_str(&t.xml10_content());
                }
            }
            Ok(Event::End(e)) if e.local_name().as_ref() == "p" => {
                if let Some(text) = paragraph_text.take() {
                    paragraph_texts.push(text);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => {
                errors += 1;
                break;
            }
            _ => {}
        }
    }
    let parsed = ttml::parse(raw);
    json!({
        "bytes": raw.len(), "paragraphs": paragraphs, "spans": spans,
        "timed_spans": timed_spans, "declared_timing": timing, "xml_errors": errors,
        "current_parser_lines": parsed.as_ref().map(|l| l.lines.len()),
        "current_parser_timed_units": parsed.as_ref().map(|l| l.lines.iter().map(|l| l.syllables.len()).sum::<usize>()),
        "paragraph_text_mismatches": parsed.as_ref().map(|l| l.lines.iter().zip(&paragraph_texts).filter(|(line, text)|line.text != text.trim()).count()),
    })
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Research probe: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let skip_current = args.iter().any(|a| a == "--no-current");
    let sample_timeline = args.iter().any(|a| a == "--timeline");
    let localized_routes = args.iter().any(|a| a == "--localized");
    args.retain(|a| a != "--no-current" && a != "--timeline" && a != "--localized");
    if sample_timeline {
        timeline()?;
    }
    let session = auth::load().map_err(|_| "No readable local session; login is required")?;
    let dev = catalog::dev_token_cached(&session.storefront)
        .map_err(|_| "Could not retrieve developer token")?;
    println!(
        "{}",
        json!({"storefront":session.storefront,"credentials_printed":false})
    );
    let snap = if skip_current {
        None
    } else {
        smtc::Player::new().ok().and_then(|p| p.snapshot())
    };
    if let Some(snap) = &snap {
        println!(
            "{}",
            json!({"current_track":{
                "title":snap.title,"artist":snap.artist,"album":snap.album,
                "duration_ms":snap.duration_ms,"position_ms":snap.raw_ms,"playing":snap.playing,
            }})
        );
        let url = format!(
            "https://amp-api.music.apple.com/v1/catalog/{}/search?term={}&types=songs&limit=25",
            session.storefront,
            encode(&format!("{} {}", snap.title, snap.artist))
        );
        let (status, data) = request(&url, &dev, &session.media_user_token)?;
        let songs = data["results"]["songs"]["data"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let summary: Vec<Value> = songs.iter().map(|s| json!({
            "id":s["id"],"title":s["attributes"]["name"],"artist":s["attributes"]["artistName"],
            "album":s["attributes"]["albumName"],"duration_ms":s["attributes"]["durationInMillis"],
            "isrc":s["attributes"]["isrc"],"content_rating":s["attributes"]["contentRating"],"has_synced":s["attributes"]["hasTimeSyncedLyrics"],
            "has_syllable":s["attributes"]["hasSyllableLyrics"],
        })).collect();
        println!(
            "{}",
            json!({"search_status":status,"search_candidates":summary})
        );
        let result = catalog::resolve_cached(
            &session.storefront,
            &snap.title,
            &snap.artist,
            &snap.album,
            snap.duration_ms,
        );
        println!(
            "{}",
            match result {
                Ok(m) => json!({"current_resolver":"matched","song_id":m.song_id}),
                Err(catalog::Error::Match(reason)) =>
                    json!({"current_resolver":"ambiguous_or_missing","reason":reason}),
                Err(_) => json!({"current_resolver":"request_failed"}),
            }
        );
    } else {
        println!("{}", json!({"current_track":null}));
    }
    let ids: Vec<String> = if args.is_empty() {
        vec![
            "1470175677".into(),
            "1478107677".into(),
            "1523636637".into(),
        ]
    } else {
        args
    };
    let mut documents: Vec<(String, String, String)> = Vec::new();
    for id in ids {
        if !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err("Song IDs must be numeric".into());
        }
        let root = format!(
            "https://amp-api.music.apple.com/v1/catalog/{}/songs/{id}",
            session.storefront
        );
        for (route, suffix, user_header) in [
            (
                "song_relationship",
                "?include=lyrics&extend=lyricsExcerpt",
                "media-user-token",
            ),
            ("syllable_lyrics", "/syllable-lyrics", "media-user-token"),
            (
                "syllable_localized_web",
                "/syllable-lyrics?l%5Blyrics%5D=en-GB&l%5Bscript%5D=en-Latn&extend=ttmlLocalizations",
                "media-user-token",
            ),
            (
                "syllable_localized_music_header",
                "/syllable-lyrics?l%5Blyrics%5D=en-GB&l%5Bscript%5D=en-Latn&extend=ttmlLocalizations",
                "Music-User-Token",
            ),
        ] {
            if route.starts_with("syllable_localized") && !localized_routes {
                continue;
            }
            let (status, data) = request_with_header(
                &format!("{root}{suffix}"),
                &dev,
                &session.media_user_token,
                user_header,
            )?;
            let raw = if route == "song_relationship" {
                data["data"][0]["relationships"]["lyrics"]["data"][0]["attributes"]["ttml"].as_str()
            } else {
                data["data"][0]["attributes"]["ttml"].as_str()
            };
            let error_codes: Vec<Value> = data["errors"]
                .as_array()
                .map(|a| a.iter().map(|e| e["code"].clone()).collect())
                .unwrap_or_default();
            let localized = data["data"][0]["attributes"]["ttmlLocalizations"].clone();
            let mut localized_summaries = Vec::new();
            summarize_localizations(&localized, "ttmlLocalizations", &mut localized_summaries);
            if let Some(raw) = raw {
                documents.push((id.clone(), route.to_owned(), raw.to_owned()));
            }
            println!(
                "{}",
                json!({"song_id":id,"route":route,"status":status,
                "ttml":raw.map(ttml_summary),"error_codes":error_codes,
                "localized_ttml":localized_summaries,
                "attribute_keys":data["data"][0]["attributes"].as_object().map(|a|a.keys().collect::<Vec<_>>())})
            );
        }
    }
    for (i, (id, route, raw)) in documents.iter().enumerate() {
        if route != "syllable_lyrics" {
            continue;
        }
        for (other_id, other_route, other_raw) in &documents[i + 1..] {
            if other_route == route {
                let a = ttml::parse(raw);
                let b = ttml::parse(other_raw);
                let line_times_equal = a.as_ref().zip(b.as_ref()).map(|(a, b)| {
                    a.lines
                        .iter()
                        .map(|l| (l.begin_ms, l.end_ms))
                        .eq(b.lines.iter().map(|l| (l.begin_ms, l.end_ms)))
                });
                let max_line_delta_ms = a.as_ref().zip(b.as_ref()).and_then(|(a, b)| {
                    a.lines
                        .iter()
                        .zip(&b.lines)
                        .map(|(a, b)| {
                            (a.begin_ms - b.begin_ms)
                                .abs()
                                .max((a.end_ms - b.end_ms).abs())
                        })
                        .max()
                });
                println!(
                    "{}",
                    json!({"syllable_document_comparison":{"a":id,"b":other_id,
                    "raw_ttml_identical":raw == other_raw,
                    "normalized_paragraph_text_identical":paragraph_text_signature(raw) == paragraph_text_signature(other_raw),
                    "line_times_identical":line_times_equal,"max_line_boundary_delta_ms":max_line_delta_ms}})
                );
            }
        }
    }
    Ok(())
}

fn paragraph_text_signature(raw: &str) -> Vec<String> {
    use quick_xml::{Reader, events::Event};
    let mut reader = Reader::from_str(raw);
    let mut current: Option<String> = None;
    let mut paragraphs = Vec::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if e.local_name().as_ref() == "p" => current = Some(String::new()),
            Ok(Event::Text(t)) => {
                if let Some(text) = current.as_mut() {
                    text.push_str(&t.xml10_content());
                }
            }
            Ok(Event::End(e)) if e.local_name().as_ref() == "p" => {
                if let Some(text) = current.take() {
                    paragraphs.push(text.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    paragraphs
}

fn summarize_localizations(value: &Value, path: &str, out: &mut Vec<Value>) {
    match value {
        Value::Object(obj) => {
            for (key, val) in obj {
                let path = format!("{path}.{key}");
                if key == "ttml" {
                    if let Some(raw) = val.as_str() {
                        out.push(json!({"path":path,"summary":ttml_summary(raw)}));
                    }
                } else {
                    summarize_localizations(val, &path, out);
                }
            }
        }
        Value::Array(arr) => {
            for (i, val) in arr.iter().enumerate() {
                summarize_localizations(val, &format!("{path}[{i}]"), out);
            }
        }
        Value::String(raw) if raw.contains("<tt") => {
            out.push(json!({"path":path,"summary":ttml_summary(raw)}))
        }
        _ => {}
    }
}

fn timeline() -> Result<(), String> {
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
    use windows_future::AsyncStatus;
    let op = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .map_err(|_| "Cannot initialize SMTC")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while op.Status().map_err(|_| "SMTC operation failed")? == AsyncStatus::Started {
        if Instant::now() >= deadline {
            return Err("SMTC initialization timed out".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let manager = op.GetResults().map_err(|_| "Cannot read SMTC sessions")?;
    let sessions = manager
        .GetSessions()
        .map_err(|_| "Cannot enumerate SMTC sessions")?;
    for i in 0..sessions.Size().map_err(|_| "Cannot count SMTC sessions")? {
        let s = sessions.GetAt(i).map_err(|_| "Cannot read SMTC session")?;
        let id = s
            .SourceAppUserModelId()
            .map_err(|_| "Cannot read SMTC app ID")?
            .to_string();
        if !id.contains("AppleInc.AppleMusicWin") {
            continue;
        }
        for _ in 0..8 {
            let t = s
                .GetTimelineProperties()
                .map_err(|_| "Cannot read SMTC timeline")?;
            let updated = t
                .LastUpdatedTime()
                .map_err(|_| "Missing SMTC timeline timestamp")?
                .UniversalTime;
            let unix_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| "System time before Unix epoch")?
                .as_millis() as i64;
            println!(
                "{}",
                json!({"smtc_timeline":{
                    "position_ms":t.Position().map_err(|_| "Missing SMTC position")?.Duration / 10_000,
                    "start_ms":t.StartTime().map_err(|_| "Missing SMTC start")?.Duration / 10_000,
                    "end_ms":t.EndTime().map_err(|_| "Missing SMTC end")?.Duration / 10_000,
                    "timeline_age_ms":unix_ms - (updated - 116_444_736_000_000_000) / 10_000,
                    "playing":s.GetPlaybackInfo().and_then(|p|p.PlaybackStatus()).ok().map(|p|p == windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing),
                }})
            );
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(())
}
