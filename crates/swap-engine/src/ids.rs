use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use swap_files::sha256_hex;

/// Ambiguous characters are removed so a host can read a code aloud.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// The operating-system random source failed. The caller must abort the
/// operation. A secret or a nonce never falls back to a weaker value.
#[derive(Debug, thiserror::Error)]
#[error("the operating system random source failed: {0}")]
pub struct RandomError(getrandom::Error);

/// A cryptographically random 128-bit value, encoded as 32 lowercase hex
/// characters. The event secret and the commitment nonce use this.
pub fn random_hex_128() -> Result<String, RandomError> {
    let mut bytes = [0_u8; 16];
    fill_random(&mut bytes)?;
    let mut hex = String::with_capacity(32);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

fn fill_random(bytes: &mut [u8]) -> Result<(), RandomError> {
    #[cfg(test)]
    if take_injected_failure() {
        return Err(RandomError(getrandom::Error::UNEXPECTED));
    }
    getrandom::fill(bytes).map_err(RandomError)
}

#[cfg(test)]
thread_local! {
    static RANDOM_FAILURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Make the next random call on this thread fail. Unit tests use this to
/// prove the fail-closed path. The flag is thread-local, so tests do not race.
#[cfg(test)]
pub(crate) fn fail_next_random() {
    RANDOM_FAILURE.with(|failure| failure.set(true));
}

#[cfg(test)]
fn take_injected_failure() -> bool {
    RANDOM_FAILURE.with(std::cell::Cell::take)
}

/// An opaque, stable track code. The code does not contain the owner, the
/// submission order, or the original title.
pub fn track_code(seed: u64, salt: u32) -> String {
    let digest = Sha256::digest(format!("msw-track-v1:{seed}:{salt}").as_bytes());
    let mut code = String::with_capacity(6);
    code.push('S');
    for byte in digest.iter().take(5) {
        code.push(ALPHABET[(byte & 31) as usize] as char);
    }
    code
}

/// An opaque track code for a new-model event. The code derives from the
/// 128-bit event secret, not from the creation time or the submission order.
pub fn track_code_from_secret(secret_hex: &str, salt: u32) -> String {
    let digest = Sha256::digest(format!("msw-track-v2:{secret_hex}:{salt}").as_bytes());
    let mut code = String::with_capacity(6);
    code.push('S');
    for byte in digest.iter().take(5) {
        code.push(ALPHABET[(byte & 31) as usize] as char);
    }
    code
}

/// A stable assignment identifier. The Discord custom id uses it as a token.
pub fn assignment_id(event_id: &str, round: u32, track_code: &str) -> String {
    let hash = sha256_hex(format!("msw-assignment-v1:{event_id}:{round}:{track_code}").as_bytes());
    format!("a{}", &hash[..16])
}

/// A unique comment identifier. A process-local sequence keeps two equal
/// comments distinct. Comment creation is not retried after a commit.
pub fn comment_id(
    event_id: &str,
    track_code: &str,
    participant_id: &str,
    kind: &str,
    body: &str,
    now: i64,
) -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let hash = sha256_hex(
        format!(
            "msw-comment-v1:{event_id}:{track_code}:{participant_id}:{kind}:{now}:{sequence}:{body}"
        )
        .as_bytes(),
    );
    format!("c{}", &hash[..16])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_random_failure_returns_an_error_instead_of_a_weak_secret() {
        fail_next_random();
        let error = random_hex_128().expect_err("a failed random source must not return a value");
        assert!(error.to_string().contains("operating system random source"));
        let next = random_hex_128().expect("the next random call succeeds");
        assert_eq!(next.len(), 32);
    }

    #[test]
    fn a_track_code_is_stable_and_readable() {
        let code = track_code(42, 0);
        assert_eq!(code, track_code(42, 0));
        assert_ne!(code, track_code(42, 1));
        assert_eq!(code.len(), 6);
        assert!(code.starts_with('S'));
        assert!(
            code.chars()
                .all(|character| character.is_ascii_alphanumeric())
        );
        assert!(!code.contains('0'));
        assert!(!code.contains('O'));
        assert!(!code.contains('I'));
    }

    #[test]
    fn the_assignment_id_is_stable_and_short() {
        let id = assignment_id("evt-1", 2, "S7F3A");
        assert_eq!(id, assignment_id("evt-1", 2, "S7F3A"));
        assert_ne!(id, assignment_id("evt-1", 3, "S7F3A"));
        assert_eq!(id.len(), 17);
        assert!(
            id.chars()
                .all(|character| character.is_ascii_alphanumeric())
        );
    }
}
