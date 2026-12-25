//! Edge voice-list parsing (`voices/list`, `docs/03-providers.md` §5.3).

use serde::Deserialize;

use crate::error::ProviderError;
use crate::providers::Voice;

#[derive(Debug, Deserialize)]
struct RawVoice {
    #[serde(rename = "ShortName")]
    short_name: String,
    #[serde(rename = "FriendlyName", default)]
    friendly_name: String,
    #[serde(rename = "Gender", default)]
    gender: Option<String>,
    #[serde(rename = "Locale", default)]
    locale: Option<String>,
    #[serde(rename = "VoiceTag", default)]
    voice_tag: Option<RawVoiceTag>,
}

#[derive(Debug, Default, Deserialize)]
struct RawVoiceTag {
    #[serde(rename = "ContentCategories", default)]
    content_categories: Vec<String>,
    #[serde(rename = "VoicePersonalities", default)]
    voice_personalities: Vec<String>,
}

/// Parse the `voices/list` payload into [`Voice`]s, sorted by locale then name.
///
/// A malformed payload is an upstream failure, not a network failure: the caller falls back
/// to the stale voice cache instead of retrying forever.
pub fn parse_voices(json: &str) -> Result<Vec<Voice>, ProviderError> {
    let raw: Vec<RawVoice> = serde_json::from_str(json).map_err(|err| ProviderError::Upstream {
        // The response itself was a 200; the body is what we could not read.
        status: 200,
        body: format!("voices/list is not a JSON array: {err}"),
    })?;

    let mut voices: Vec<Voice> = raw
        .into_iter()
        .filter(|voice| !voice.short_name.trim().is_empty())
        .map(into_voice)
        .collect();

    voices.sort_by(|a, b| {
        a.lang
            .as_deref()
            .unwrap_or("")
            .cmp(b.lang.as_deref().unwrap_or(""))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    voices.dedup_by(|a, b| a.id == b.id);
    Ok(voices)
}

fn into_voice(raw: RawVoice) -> Voice {
    let name = display_name(&raw.short_name, &raw.friendly_name);
    let lang = raw
        .locale
        .map(|locale| locale.trim().to_string())
        .filter(|locale| !locale.is_empty());
    let gender = raw
        .gender
        .map(|gender| gender.trim().to_string())
        .filter(|gender| matches!(gender.as_str(), "Female" | "Male"));

    let mut tags: Vec<String> = Vec::new();
    if let Some(voice_tag) = raw.voice_tag {
        for tag in voice_tag
            .content_categories
            .into_iter()
            .chain(voice_tag.voice_personalities)
        {
            let tag = tag.trim().to_string();
            if !tag.is_empty() && !tags.contains(&tag) && tags.len() < 4 {
                tags.push(tag);
            }
        }
    }

    Voice {
        id: raw.short_name.trim().to_string(),
        name,
        lang,
        gender,
        tags,
    }
}

/// `"Microsoft Aria Online (Natural) - English (United States)"` → `"Aria"`.
fn display_name(short_name: &str, friendly_name: &str) -> String {
    let mut name = friendly_name.trim();
    if let Some(rest) = name.strip_prefix("Microsoft ") {
        name = rest;
    }
    let cleaned = name.replace(" Online (Natural)", "");
    let short = cleaned.split(" - ").next().unwrap_or(&cleaned).trim();
    if short.is_empty() {
        short_name.to_string()
    } else {
        short.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
        {
            "FriendlyName": "Microsoft Aria Online (Natural) - English (United States)",
            "ShortName": "en-US-AriaNeural",
            "Gender": "Female",
            "Locale": "en-US",
            "VoiceTag": {
                "ContentCategories": ["News", "Novel"],
                "VoicePersonalities": ["Positive", "Confident", "Warm", "Honest", "Extra"]
            }
        },
        {
            "FriendlyName": "Microsoft Guy Online (Natural) - English (United States)",
            "ShortName": "en-US-GuyNeural",
            "Gender": "Male",
            "Locale": "en-US",
            "VoiceTag": {"ContentCategories": ["News"], "VoicePersonalities": ["Passion"]}
        },
        {
            "FriendlyName": "Microsoft Xiaoxiao Online (Natural) - Chinese (Mainland)",
            "ShortName": "zh-CN-XiaoxiaoNeural",
            "Gender": "Female",
            "Locale": "zh-CN"
        },
        {
            "FriendlyName": "",
            "ShortName": "en-GB-SoniaNeural",
            "Gender": "Unknown",
            "Locale": ""
        },
        {"ShortName": "   "}
    ]"#;

    #[test]
    fn parses_and_sorts_by_locale_then_name() {
        let voices = parse_voices(SAMPLE).unwrap();
        let ids: Vec<&str> = voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "en-GB-SoniaNeural",
                "en-US-AriaNeural",
                "en-US-GuyNeural",
                "zh-CN-XiaoxiaoNeural"
            ],
            "blank ShortName entries are dropped, rest sorted by locale then name"
        );

        let aria = &voices[1];
        assert_eq!(aria.name, "Aria");
        assert_eq!(aria.lang.as_deref(), Some("en-US"));
        assert_eq!(aria.gender.as_deref(), Some("Female"));
        assert_eq!(aria.tags, ["News", "Novel", "Positive", "Confident"]);
    }

    #[test]
    fn falls_back_to_the_short_name_when_there_is_no_friendly_name() {
        let voices = parse_voices(SAMPLE).unwrap();
        let sonia = &voices[0];
        assert_eq!(sonia.name, "en-GB-SoniaNeural");
        assert_eq!(sonia.lang, None, "empty locale is not a language");
        assert_eq!(sonia.gender, None, "unknown gender is not Female/Male");
        assert!(sonia.tags.is_empty());
    }

    #[test]
    fn a_malformed_payload_is_an_upstream_error() {
        let err = parse_voices("{\"not\":\"an array\"}").unwrap_err();
        assert!(matches!(err, ProviderError::Upstream { status: 200, .. }));
        assert!(!err.is_retryable(), "the cache fallback handles this");
        assert!(parse_voices("").is_err());
    }
}
