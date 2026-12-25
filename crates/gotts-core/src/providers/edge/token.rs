//! The v2 `Sec-MS-GEC` token — a bit-exact port of `edge-tts` 7.4.2 `drm.py`.
//!
//! Microsoft requires a token derived from the current time and their public client
//! token. **Version 2** (live since late 2026) is `"<CS64>-<SHA256>"`, where both halves
//! are custom digests over `"{ticks}{TRUSTED_CLIENT_TOKEN}"`. A v1 plain-SHA-256 token now
//! gets `HTTP 403` on the WebSocket handshake (verified against the live service).
//!
//! Do not "simplify" the constants, the padding or the pre-block: the service rejects
//! anything else. The known-answer tests at the bottom were generated with the reference
//! Python implementation, so a mistake here fails `cargo test`, not a user's synthesis.

use std::sync::atomic::{AtomicI64, Ordering};

/// Microsoft's public client token for the Read Aloud endpoint.
pub const TRUSTED_CLIENT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";

/// Seconds between the Unix epoch and 1601-01-01 (Windows FILETIME).
const WIN_EPOCH_SECONDS: i64 = 11_644_473_600;
/// 100 ns ticks per second.
const TICKS_PER_SECOND: i64 = 10_000_000;
/// The token is rounded down to this boundary, so it is stable for 5 minutes.
const TOKEN_WINDOW_SECONDS: i64 = 300;

/// Process-wide clock correction, applied to every token we derive.
///
/// Mirrors `DRM.clock_skew_seconds`: if the system clock is off, the handshake fails with
/// 403 and the response carries the server's `Date` — we adopt it and retry once.
static CLOCK_SKEW_SECONDS: AtomicI64 = AtomicI64::new(0);

/// Current Unix time, corrected by any skew learned from the service.
pub fn now_unix_seconds() -> i64 {
    chrono::Utc::now().timestamp() + CLOCK_SKEW_SECONDS.load(Ordering::Relaxed)
}

/// Adopt the server clock from an HTTP `Date` header (RFC 2616/2822).
///
/// Returns the applied correction in seconds, or `None` when the header is unusable.
pub fn adjust_clock_skew_from_server_date(date_header: &str) -> Option<i64> {
    let server = chrono::DateTime::parse_from_rfc2822(date_header.trim())
        .ok()?
        .timestamp();
    let delta = server - now_unix_seconds();
    CLOCK_SKEW_SECONDS.fetch_add(delta, Ordering::Relaxed);
    Some(delta)
}

/// Test seam: reset the learned skew.
#[cfg(test)]
fn reset_clock_skew() {
    CLOCK_SKEW_SECONDS.store(0, Ordering::Relaxed);
}

/// The token for a given Unix time: `"<16 hex>-<64 hex>"`, uppercase.
pub fn sec_ms_gec_token(now_unix_seconds: i64) -> String {
    let input = token_input(now_unix_seconds);
    let digest = sha256_digest(&input);
    let (cs64_a, cs64_b) = cs64_digest(&input, &digest);

    // `struct.pack("<II", a, b).hex().upper()` — little-endian word order, not `{:08X}`.
    let mut cs64 = [0u8; 8];
    cs64[..4].copy_from_slice(&cs64_a.to_le_bytes());
    cs64[4..].copy_from_slice(&cs64_b.to_le_bytes());

    format!("{}-{}", hex::encode_upper(cs64), hex::encode_upper(digest))
}

/// `"{ticks}{TRUSTED_CLIENT_TOKEN}"` — the bytes both digests are computed over.
fn token_input(now_unix_seconds: i64) -> Vec<u8> {
    let mut ticks = now_unix_seconds.saturating_add(WIN_EPOCH_SECONDS);
    ticks -= ticks.rem_euclid(TOKEN_WINDOW_SECONDS);
    let ticks = ticks.saturating_mul(TICKS_PER_SECOND);
    format!("{ticks}{TRUSTED_CLIENT_TOKEN}").into_bytes()
}

// ── The custom SHA-256 variant ───────────────────────────────────────────────

const SHA256_INITIAL: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];
const SHA256_STATE: [u32; 8] = [
    0xFD9FBEA2, 0x91243CE7, 0xBE499094, 0xCD2E1E0A, 0x6C006F49, 0x04BD35AB, 0xFEB0A7E4, 0x03EFFBD2,
];
const SHA256_SCHEDULE: [u32; 14] = [
    0xEB24BF9E, 0x1558691F, 0xA0C09EE2, 0x0CFA32BA, 0xA622EE8C, 0xD1DD9491, 0xC0DD25A0, 0xF9E70AB6,
    0xF0C31573, 0x7058CE4E, 0x7188E606, 0x00E5AB33, 0xD258B060, 0x72766564,
];
/// Standard SHA-256 round constants, except that the pre-block uses [`SHA256_ADJUSTMENT`]
/// at index 14.
const SHA256_ROUND_CONSTANTS: [u32; 64] = [
    0x428A2F98, 0x71374491, 0xB5C0FBCF, 0xE9B5DBA5, 0x3956C25B, 0x59F111F1, 0x923F82A4, 0xAB1C5ED5,
    0xD807AA98, 0x12835B01, 0x243185BE, 0x550C7DC3, 0x72BE5D74, 0x80DEB1FE, 0x9BDC06A7, 0xC19BF174,
    0xE49B69C1, 0xEFBE4786, 0x0FC19DC6, 0x240CA1CC, 0x2DE92C6F, 0x4A7484AA, 0x5CB0A9DC, 0x76F988DA,
    0x983E5152, 0xA831C66D, 0xB00327C8, 0xBF597FC7, 0xC6E00BF3, 0xD5A79147, 0x06CA6351, 0x14292967,
    0x27B70A85, 0x2E1B2138, 0x4D2C6DFC, 0x53380D13, 0x650A7354, 0x766A0ABB, 0x81C2C92E, 0x92722C85,
    0xA2BFE8A1, 0xA81A664B, 0xC24B8B70, 0xC76C51A3, 0xD192E819, 0xD6990624, 0xF40E3585, 0x106AA070,
    0x19A4C116, 0x1E376C08, 0x2748774C, 0x34B0BCB5, 0x391C0CB3, 0x4ED8AA4A, 0x5B9CCA4F, 0x682E6FF3,
    0x748F82EE, 0x78A5636F, 0x84C87814, 0x8CC70208, 0x90BEFFFA, 0xA4506CEB, 0xBEF9A3F7, 0xC67178F2,
];
const SHA256_ADJUSTMENT: u32 = 0xC9DC_06A7;
const SHA256_SIGMA0_ADJUSTMENT: u32 = 0x059C_0B80;
const SHA256_SIGMA1_ADJUSTMENT: u32 = 0x000B_92C0;

fn small_sigma0(v: u32) -> u32 {
    v.rotate_right(7) ^ v.rotate_right(18) ^ (v >> 3)
}

fn small_sigma1(v: u32) -> u32 {
    v.rotate_right(17) ^ v.rotate_right(19) ^ (v >> 10)
}

fn big_sigma0(v: u32) -> u32 {
    v.rotate_right(2) ^ v.rotate_right(13) ^ v.rotate_right(22)
}

fn big_sigma1(v: u32) -> u32 {
    v.rotate_right(6) ^ v.rotate_right(11) ^ v.rotate_right(25)
}

fn choose(e: u32, f: u32, g: u32) -> u32 {
    (e & f) ^ (!e & g)
}

fn majority(a: u32, b: u32, c: u32) -> u32 {
    (a & b) | (c & (a | b))
}

/// Standard message-schedule expansion from `first_word` to 64.
fn expand_schedule(words: &mut [u32; 64], first_word: usize) {
    for index in first_word..64 {
        words[index] = small_sigma1(words[index - 2])
            .wrapping_add(words[index - 7])
            .wrapping_add(small_sigma0(words[index - 15]))
            .wrapping_add(words[index - 16]);
    }
}

/// The SHA-256 compression function, optionally resuming at `first_round`.
///
/// `first_round == 14` selects the modified constant at index 14 (the pre-block path).
fn rounds(state: [u32; 8], words: &[u32; 64], first_round: usize) -> [u32; 8] {
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
    for index in first_round..64 {
        let constant = if first_round == 14 && index == 14 {
            SHA256_ADJUSTMENT
        } else {
            SHA256_ROUND_CONSTANTS[index]
        };
        let t1 = h
            .wrapping_add(big_sigma1(e))
            .wrapping_add(choose(e, f, g))
            .wrapping_add(constant)
            .wrapping_add(words[index]);
        let t2 = big_sigma0(a).wrapping_add(majority(a, b, c));
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    [a, b, c, d, e, f, g, h]
}

/// The non-standard initial state: one pre-block over the first 7 input bytes.
fn sha256_init(prefix: &[u8]) -> [u32; 8] {
    assert!(prefix.len() >= 7, "token prefix needs 7 bytes");
    let mut words = [0u32; 64];
    words[14] = (u32::from(prefix[0]) << 16) | (u32::from(prefix[1]) << 8) | u32::from(prefix[2]);
    words[15] = u32::from_be_bytes([prefix[3], prefix[4], prefix[5], prefix[6]]);

    for index in 16..30 {
        let mut value = SHA256_SCHEDULE[index - 16];
        let sigma1 = small_sigma1(words[index - 2]);
        value = value.wrapping_add(if index == 16 {
            sigma1 ^ SHA256_SIGMA1_ADJUSTMENT
        } else {
            sigma1
        });
        if index >= 21 {
            value = value.wrapping_add(words[index - 7]);
        }
        if index >= 29 {
            let sigma0 = small_sigma0(words[index - 15]);
            value = value.wrapping_add(if index == 29 {
                sigma0 ^ SHA256_SIGMA0_ADJUSTMENT
            } else {
                sigma0
            });
        }
        words[index] = value;
    }

    words[30] = small_sigma1(words[28])
        .wrapping_add(words[23])
        .wrapping_add(small_sigma0(words[15]))
        .wrapping_add(words[14])
        .wrapping_add(SHA256_ADJUSTMENT)
        .wrapping_sub(SHA256_ROUND_CONSTANTS[14]);

    expand_schedule(&mut words, 31);
    let working = rounds(SHA256_STATE, &words, 14);

    let mut out = [0u32; 8];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = SHA256_INITIAL[index].wrapping_add(working[index]);
    }
    out
}

/// The 32-byte digest for the token input.
fn sha256_digest(data: &[u8]) -> [u8; 32] {
    assert!(data.len() >= 7, "token input needs at least 7 bytes");

    // Padding is *not* plain SHA-256: the length field counts 57 + len(data) bytes.
    let length = 57 + data.len();
    let zeros = (64 - ((data.len() + 2) % 64)) % 64;
    let mut padded = Vec::with_capacity(data.len() + zeros + 16);
    padded.extend_from_slice(&data[7..]);
    padded.push(0x80);
    padded.resize(padded.len() + zeros, 0);
    padded.extend_from_slice(&((length as u64) * 8).to_be_bytes());
    debug_assert_eq!(padded.len() % 64, 0);

    let mut state = sha256_init(&data[..7]);
    for block in padded.chunks(64) {
        let mut words = [0u32; 64];
        for (index, chunk) in block.chunks(4).enumerate() {
            words[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        expand_schedule(&mut words, 16);
        let working = rounds(state, &words, 0);
        for (index, slot) in state.iter_mut().enumerate() {
            *slot = slot.wrapping_add(working[index]);
        }
    }

    let mut out = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

// ── CS64 ─────────────────────────────────────────────────────────────────────

const CS64_FACTOR: u32 = 0x8289_3933;
const CS64_ADJUSTMENT0: u32 = 0xF2F9_0B1A;
const CS64_ADJUSTMENT1: u32 = 0x0B1A_0000;
const CS64_COEFFICIENTS: [(u32, u32); 14] = [
    (0xE82E_91B1, 0xB327_00D0),
    (0x44DE_24C6, 0x88DF_F51D),
    (0x3BEB_65BC, 0x2951_4038),
    (0xC89C_5933, 0xB328_CBDF),
    (0x8D1E_C211, 0xD405_B4D5),
    (0x314E_F5D5, 0x26E5_5F3C),
    (0xE924_91B1, 0x6078_01C6),
    (0xF0A5_B9D5, 0x82B2_C1FB),
    (0x0606_4CF3, 0xFA51_A3DA),
    (0xDA79_FA60, 0x207C_C464),
    (0xBED2_0560, 0x3C3C_74F3),
    (0x89F9_C9F8, 0xD2D1_4B61),
    (0x35FA_38C6, 0xBB04_A2C1),
    (0xCB49_E3C6, 0xC562_6167),
];

/// Little-endian u32 words, zero-padded to a multiple of 4 bytes and to an even count.
fn words_le4_even(data: &[u8]) -> Vec<u32> {
    let mut words: Vec<u32> = data
        .chunks(4)
        .map(|chunk| {
            let mut buf = [0u8; 4];
            buf[..chunk.len()].copy_from_slice(chunk);
            u32::from_le_bytes(buf)
        })
        .collect();
    if words.len() % 2 == 1 {
        words.push(0);
    }
    words
}

/// The two CS64 words, derived from the input and the SHA-256 digest.
fn cs64_digest(data: &[u8], digest: &[u8; 32]) -> (u32, u32) {
    let key_a = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) | 1;
    let key_b = u32::from_le_bytes([digest[4], digest[5], digest[6], digest[7]]) | 1;
    let factors = [
        key_a.wrapping_mul(CS64_FACTOR),
        key_b.wrapping_mul(CS64_FACTOR),
    ];

    let mut terms: Vec<u32> = CS64_COEFFICIENTS
        .iter()
        .enumerate()
        .map(|(index, (coefficient, _))| coefficient.wrapping_mul(factors[index % 2]))
        .collect();
    let mut offsets: Vec<u32> = CS64_COEFFICIENTS
        .iter()
        .map(|(_, offset)| *offset)
        .collect();

    let mut prefixed = Vec::with_capacity(data.len() + 1);
    prefixed.push(0u8);
    prefixed.extend_from_slice(data);
    for (index, word) in words_le4_even(&prefixed).into_iter().enumerate() {
        let even = index % 2 == 0;
        let key = if even { key_a } else { key_b };
        let multiplier = if even { 0xEF05_69FB } else { 0xC317_13DB };

        let mut term = word.wrapping_mul(key);
        let mut offset = word.rotate_left(16).wrapping_mul(multiplier);
        if index == 0 {
            term = term.wrapping_add(CS64_ADJUSTMENT0.wrapping_mul(factors[0]));
            offset = offset.wrapping_add(CS64_ADJUSTMENT1);
        }
        terms.push(term);
        offsets.push(offset);
    }

    let mut swap_acc: u32 = 0;
    let mut swap_last: u32 = 0;
    let mut state: u32 = 0;
    let mut acc: u32 = 0;

    for pair in 0..terms.len() / 2 {
        let x = terms[pair * 2];
        let y = terms[pair * 2 + 1];
        let offset_x = offsets[pair * 2];
        let offset_y = offsets[pair * 2 + 1];

        let q = offset_x
            .wrapping_add(x)
            .rotate_left(16)
            .wrapping_mul(0x76F5_0F34);
        swap_acc =
            swap_acc.wrapping_add(q.rotate_left(16).wrapping_mul(0xC3EF_EA97).wrapping_add(q));

        let q = offset_y
            .wrapping_add(y)
            .rotate_left(16)
            .wrapping_mul(0x1881_CE3C);
        swap_last = q.rotate_left(16).wrapping_mul(0x35BD_1EC9).wrapping_add(q);
        swap_acc = swap_acc.wrapping_add(swap_last);

        state = state.wrapping_mul(key_a).wrapping_add(x);
        state = state.rotate_left(16).wrapping_mul(0xCF98_B111);
        state = state.rotate_left(16).wrapping_mul(0x8708_5B9F);
        state = state.rotate_left(16).wrapping_mul(0x12CE_B96D);
        state = state.rotate_left(16).wrapping_mul(0x257E_1D83);
        acc = acc.wrapping_add(state);

        let mut t = state.wrapping_mul(key_b).wrapping_add(y);
        t = t.rotate_left(16).wrapping_mul(0xA274_16F5);
        t = t.rotate_left(16).wrapping_mul(0xD383_96FF);
        state = t
            .rotate_left(16)
            .wrapping_mul(0x7C93_2B89)
            .rotate_left(16)
            .wrapping_mul(0xBFA4_9F69);
        acc = acc.wrapping_add(state);
    }

    (swap_last ^ state, swap_acc ^ acc)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Token input for 2025-12-29T20:00:00Z (the 5-minute window boundary).
    const SAMPLE_INPUT: &str = "1341151200000000006A5AA1D4EAFF4E9FB37E23D68491D6F4";

    #[test]
    fn token_matches_the_reference_implementation() {
        // Generated with edge-tts 7.4.2 `generate_sec_ms_gec_v2`.
        assert_eq!(
            sec_ms_gec_token(1_767_038_400),
            "DFFBBCA0941EB724-6E0BE01FCB93829D7A52DC271D9DEB43734E19D8ED68006E5F6594AEB9F2FFDD"
        );
        assert_eq!(
            sec_ms_gec_token(1_767_038_401),
            "DFFBBCA0941EB724-6E0BE01FCB93829D7A52DC271D9DEB43734E19D8ED68006E5F6594AEB9F2FFDD",
            "same 5-minute window"
        );
        assert_eq!(
            sec_ms_gec_token(1_767_038_999),
            "07BAB2C85F2ACDA7-1D7F34D7AEBD3512B6D7E78A135492FB015C9759F8C82993AD34349B3F3F4509"
        );
        assert_eq!(
            sec_ms_gec_token(1_767_039_000),
            "D2BFE351AC5F64CE-CDC4C7323295E92B568856E558D43B4F3BEB2BC32BBAE8C671A560DF2B5B7B6E"
        );
        assert_eq!(
            sec_ms_gec_token(1_800_000_000),
            "99E54519B490BE5C-E162DB0977FBDCB9B86DD8148BF1BCDC3C0303176CE39852A42B415935C20654"
        );
    }

    #[test]
    fn token_shape_is_cs64_dash_sha256() {
        let token = sec_ms_gec_token(1_767_038_400);
        let (cs64, sha) = token.split_once('-').expect("two halves");
        assert_eq!(cs64.len(), 16);
        assert_eq!(sha.len(), 64);
        assert!(
            token.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
                && !token.chars().any(|c| c.is_ascii_lowercase()),
            "uppercase hex only: {token}"
        );
    }

    #[test]
    fn token_input_rounds_down_to_a_five_minute_window() {
        assert_eq!(token_input(1_767_038_400), SAMPLE_INPUT.as_bytes().to_vec());
        assert_eq!(token_input(1_767_038_401), token_input(1_767_038_400));
        assert_ne!(token_input(1_767_038_700), token_input(1_767_038_400));
    }

    #[test]
    fn digest_and_cs64_match_the_reference_components() {
        let input = SAMPLE_INPUT.as_bytes();
        let digest = sha256_digest(input);
        assert_eq!(
            hex::encode_upper(digest),
            "6E0BE01FCB93829D7A52DC271D9DEB43734E19D8ED68006E5F6594AEB9F2FFDD"
        );

        let (a, b) = cs64_digest(input, &digest);
        let mut packed = [0u8; 8];
        packed[..4].copy_from_slice(&a.to_le_bytes());
        packed[4..].copy_from_slice(&b.to_le_bytes());
        assert_eq!(hex::encode_upper(packed), "DFFBBCA0941EB724");
    }

    #[test]
    fn pre_block_state_matches_the_reference() {
        let state = sha256_init(&SAMPLE_INPUT.as_bytes()[..7]);
        assert_eq!(
            state,
            [
                0x2618_5EA8,
                0x3167_FDF3,
                0xC4E3_C182,
                0xECF9_D8DD,
                0xBFC7_DCF8,
                0x107F_C14A,
                0x83FF_E61A,
                0x84FE_3162
            ]
        );
    }

    #[test]
    fn words_are_little_endian_and_even() {
        // 4 bytes → 1 word → padded to an even count.
        assert_eq!(words_le4_even(&[1, 0, 0, 0]), vec![1, 0]);
        // 5 bytes → zero-padded to 8 → 2 words.
        assert_eq!(words_le4_even(&[1, 0, 0, 0, 2]), vec![1, 2]);
        assert_eq!(words_le4_even(&[1, 0, 0, 0, 2, 0]), vec![1, 2]);
        assert_eq!(words_le4_even(&[]), Vec::<u32>::new());
        assert_eq!(words_le4_even(&[1, 2, 3, 4, 5]), vec![0x0403_0201, 5]);
        // 1 byte → 1 word → padded, so the CS64 loop always has pairs.
        assert_eq!(words_le4_even(&[7]), vec![7, 0]);
    }

    #[test]
    fn skew_is_learned_from_the_server_date() {
        reset_clock_skew();
        let before = now_unix_seconds();

        // What the service would send if our clock were 90 s fast. Derived from "now" so the
        // test never depends on the wall clock of the day it runs.
        let server = chrono::Utc::now().timestamp() - 90;
        let header = chrono::DateTime::from_timestamp(server, 0)
            .expect("valid timestamp")
            .to_rfc2822();
        let delta = adjust_clock_skew_from_server_date(&header).expect("RFC 2822 date");
        assert!(
            (delta + 90).abs() <= 1,
            "we adopt the server clock wholesale, got {delta}"
        );
        assert!((now_unix_seconds() - before - delta).abs() <= 2);
        reset_clock_skew();

        assert!(
            adjust_clock_skew_from_server_date("not a date").is_none(),
            "an unparseable header leaves the clock alone"
        );
    }
}
