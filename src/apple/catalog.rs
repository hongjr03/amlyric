//! Apple Music developer token, account validation and lyrics by native song ID.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";
const AMP: &str = "https://amp-api.music.apple.com/v1";
const TOKEN_MARK: &str = "eyJ0eXAiOiJKV1QiLCJhbGciOiJFUzI1NiIsImtpZCI6IldlYlBsYXlLaWQifQ.";

#[derive(Debug)]
pub enum Error {
    Unauthorized,
    Http(u16, String),
    Parse(String),
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unauthorized => write!(f, "Apple 返回 401/403，登录或目录 token 已失效"),
            Error::Http(s, b) => write!(f, "HTTP {s}: {b}"),
            Error::Parse(e) => write!(f, "响应解析失败: {e}"),
            Error::Other(e) => write!(f, "{e}"),
        }
    }
}

const TOKEN_TTL: Duration = Duration::from_secs(6 * 3600);
static TOKEN_CACHE: Mutex<Option<(String, Instant)>> = Mutex::new(None);

pub fn invalidate_token() {
    *TOKEN_CACHE.lock().unwrap() = None;
}

pub fn dev_token_cached(storefront: &str) -> Result<String, Error> {
    if let Some((t, at)) = TOKEN_CACHE.lock().unwrap().as_ref()
        && at.elapsed() < TOKEN_TTL
    {
        return Ok(t.clone());
    }
    let t = dev_token(storefront).map_err(Error::Other)?;
    *TOKEN_CACHE.lock().unwrap() = Some((t.clone(), Instant::now()));
    Ok(t)
}

pub struct Resp {
    pub status: u16,
    pub body: String,
}

fn http(url: &str, headers: &[(&str, String)]) -> Result<Resp, String> {
    let mut c = Command::new("curl");
    c.args([
        "-sS",
        "-m",
        "20",
        "-A",
        UA,
        "-w",
        "\n__AMLYRIC_STATUS__%{http_code}",
    ]);
    if headers.is_empty() {
        c.arg("-L");
    }
    if headers
        .iter()
        .any(|(k, v)| k.contains(['\r', '\n']) || v.contains(['\r', '\n']))
    {
        return Err("无效的 HTTP header".into());
    }
    let escape = |value: &str| value.replace('\\', "\\\\").replace('"', "\\\"");
    let config = headers
        .iter()
        .map(|(k, v)| format!("header = \"{}: {}\"\n", escape(k), escape(v)))
        .collect::<String>();
    c.args(["--config", "-"])
        .arg(url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    let mut child = c.spawn().map_err(|_| "无法执行 curl".to_string())?;
    child
        .stdin
        .take()
        .ok_or("缺少 curl stdin")?
        .write_all(config.as_bytes())
        .map_err(|_| "无法发送 curl 配置")?;
    let out = child.wait_with_output().map_err(|_| "无法等待 curl")?;
    if !out.status.success() {
        return Err("curl 网络请求失败".into());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, code) = text
        .rsplit_once("__AMLYRIC_STATUS__")
        .ok_or_else(|| "curl 输出缺少状态码".to_string())?;
    let status: u16 = code
        .trim()
        .parse()
        .map_err(|e| format!("curl 状态码异常: {e}"))?;
    Ok(Resp {
        status,
        body: body.to_string(),
    })
}

fn find_js_asset(html: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = html[from..].find("/assets/") {
        let start = from + i + "/assets/".len();
        let rest = &html[start..];
        let n = rest.find(['"', '\'', '>', '?', ' ']).unwrap_or(rest.len());
        let cand = &rest[..n];
        if cand.ends_with(".js") {
            return Some(cand.to_string());
        }
        from = start;
    }
    None
}

fn find_token(hay: &str, mark: &str) -> Option<String> {
    let i = hay.find(mark)?;
    let rest = &hay[i + mark.len()..];
    let n = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
        .unwrap_or(rest.len());
    if n < 20 {
        return None;
    }
    Some(format!("{mark}{}", &rest[..n]))
}

/// 从 web 前端 bundle 里抠公开的 WebPlayKid dev token。
pub fn dev_token(storefront: &str) -> Result<String, String> {
    let browse = http(&format!("https://music.apple.com/{storefront}/browse"), &[])?;
    if browse.status != 200 {
        return Err(format!("music.apple.com 返回 HTTP {}", browse.status));
    }
    if let Some(t) = find_token(&browse.body, TOKEN_MARK) {
        return Ok(t);
    }
    let asset =
        find_js_asset(&browse.body).ok_or_else(|| "页面里找不到 /assets/*.js".to_string())?;
    let js = http(&format!("https://music.apple.com/assets/{asset}"), &[])?;
    if js.status != 200 {
        return Err(format!("bundle 返回 HTTP {}", js.status));
    }
    find_token(&js.body, TOKEN_MARK).ok_or_else(|| "bundle 里找不到 WebPlayKid token".to_string())
}

/// Select a valid TTML asset only from documented lyric attribute locations.
/// Localizations may themselves contain XML strings or nested locale objects.
fn lyric_document(value: &serde_json::Value) -> Result<Option<String>, Error> {
    fn localized(value: &serde_json::Value, out: &mut Vec<String>, depth: usize) {
        if depth > 8 {
            return;
        }
        match value {
            serde_json::Value::String(xml) if xml.trim_start().starts_with('<') => {
                out.push(xml.clone())
            }
            serde_json::Value::Object(map) => {
                for child in map.values() {
                    localized(child, out, depth + 1);
                }
            }
            serde_json::Value::Array(list) => {
                for child in list {
                    localized(child, out, depth + 1);
                }
            }
            _ => {}
        }
    }
    let mut raw = Vec::new();
    if let Some(items) = value["data"].as_array() {
        for item in items {
            for attrs in std::iter::once(&item["attributes"]).chain(
                item["relationships"]["lyrics"]["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|i| &i["attributes"]),
            ) {
                if let Some(xml) = attrs["ttml"].as_str() {
                    raw.push(xml.to_string());
                }
                localized(&attrs["ttmlLocalizations"], &mut raw, 0);
            }
        }
    }
    let had_documents = !raw.is_empty();
    let best = raw
        .into_iter()
        .filter_map(|xml| crate::lyrics::parse(&xml).map(|lyrics| (lyrics.quality(), xml)))
        .max_by_key(|(quality, _)| *quality)
        .map(|(_, xml)| xml);
    if best.is_none() && had_documents {
        Err(Error::Parse("TTML 文档不完整或时间轴无效".into()))
    } else {
        Ok(best)
    }
}

fn auth_headers(dev_token: &str, media_token: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Authorization", format!("Bearer {dev_token}")),
        ("media-user-token", media_token.to_string()),
        ("Origin", "https://music.apple.com".into()),
        ("Referer", "https://music.apple.com/".into()),
    ]
}

/// `/v1/me/account` 用来判断登录是否还有效。
pub fn account(dev_token: &str, media_token: &str) -> Result<Resp, String> {
    http(
        &format!("{AMP}/me/account"),
        &auth_headers(dev_token, media_token),
    )
}

/// Artwork follows the authoritative native ID; no metadata search or user token.
pub fn artwork_url(storefront: &str, song_id: &str) -> Result<Option<String>, Error> {
    if song_id.is_empty()
        || !song_id.bytes().all(|b| b.is_ascii_digit())
        || storefront.len() != 2
        || !storefront.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return Err(Error::Other("无效的歌曲 ID 或地区".into()));
    }
    let dev = dev_token_cached(storefront)?;
    let resp = http(
        &format!("{AMP}/catalog/{storefront}/songs/{song_id}"),
        &[
            ("Authorization", format!("Bearer {dev}")),
            ("Origin", "https://music.apple.com".into()),
        ],
    )
    .map_err(Error::Other)?;
    if resp.status == 404 {
        return Ok(None);
    }
    if resp.status != 200 {
        return Err(Error::Http(resp.status, String::new()));
    }
    let value: serde_json::Value =
        serde_json::from_str(&resp.body).map_err(|_| Error::Parse("封面 JSON 无效".into()))?;
    Ok(value["data"][0]["attributes"]["artwork"]["url"]
        .as_str()
        .map(|url| {
            url.replace("{w}", "256")
                .replace("{h}", "256")
                .replace("{f}", "jpg")
        }))
}

pub fn fetch_lyrics_cached(
    media_token: &str,
    storefront: &str,
    song_id: &str,
) -> Result<Option<String>, Error> {
    if song_id.is_empty()
        || !song_id.bytes().all(|b| b.is_ascii_digit())
        || storefront.len() != 2
        || !storefront.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return Err(Error::Other("无效的歌曲 ID 或地区".into()));
    }
    for attempt in 0..2 {
        let dev = dev_token_cached(storefront)?;
        let result = fetch_routes(|suffix| {
            http(
                &format!("{AMP}/catalog/{storefront}/songs/{song_id}{suffix}"),
                &auth_headers(&dev, media_token),
            )
            .map_err(Error::Other)
        });
        match result {
            Err(Error::Unauthorized) if attempt == 0 => invalidate_token(),
            result => return result,
        }
    }
    Err(Error::Unauthorized)
}

fn fetch_routes(
    mut request: impl FnMut(&str) -> Result<Resp, Error>,
) -> Result<Option<String>, Error> {
    for suffix in ["/syllable-lyrics", "?include=lyrics&extend=lyricsExcerpt"] {
        let response = request(suffix)?;
        match response.status {
            401 | 403 => return Err(Error::Unauthorized),
            404 | 204 => continue,
            200 => {
                let value: serde_json::Value = serde_json::from_str(&response.body)
                    .map_err(|_| Error::Parse("歌词 JSON 无效".into()))?;
                if let Some(xml) = lyric_document(&value)? {
                    return Ok(Some(xml));
                }
            }
            status => return Err(Error::Http(status, String::new())),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_syllable_asset_falls_back_but_server_failure_retries() {
        let line = r#"<tt><body><p begin="1" end="3">line</p></body></tt>"#;
        let mut called = vec![];
        let result=fetch_routes(|suffix|{
            called.push(suffix.to_string());
            Ok(if suffix=="/syllable-lyrics" {Resp{status:404,body:String::new()}}
               else{Resp{status:200,body:serde_json::json!({"data":[{"relationships":{"lyrics":{"data":[{"attributes":{"ttml":line}}]}}}]}).to_string()}})
        }).unwrap();
        assert_eq!(result.as_deref(), Some(line));
        assert_eq!(called.len(), 2);
        let mut count = 0;
        let result = fetch_routes(|_| {
            count += 1;
            Ok(Resp {
                status: 503,
                body: String::new(),
            })
        });
        assert!(matches!(result, Err(Error::Http(503, _))));
        assert_eq!(count, 1);
    }
    #[test]
    fn localized_word_asset_wins_without_combining_documents() {
        let line = r#"<tt><body><p begin="1" end="3">hello world</p></body></tt>"#;
        let word = r#"<tt><body><p begin="1" end="3"><span begin="1" end="2">hello</span> <span begin="2" end="3">world</span></p></body></tt>"#;
        let payload = serde_json::json!({"data":[{"attributes":{"ttml":line,"ttmlLocalizations":{"en":{"ttml":word}}}}]});
        assert_eq!(lyric_document(&payload).unwrap().as_deref(), Some(word));
        let fallback = serde_json::json!({"data":[{"relationships":{"lyrics":{"data":[{"attributes":{"ttml":line}}]}}}]});
        assert_eq!(lyric_document(&fallback).unwrap().as_deref(), Some(line));
    }
    #[test]
    fn malformed_lyric_asset_is_an_error_instead_of_no_lyrics() {
        let payload = serde_json::json!({"data":[{"attributes":{"ttml":"<tt><body>"}}]});
        assert!(matches!(lyric_document(&payload), Err(Error::Parse(_))));
        assert!(
            lyric_document(&serde_json::json!({"data":[]}))
                .unwrap()
                .is_none()
        );
    }
}
