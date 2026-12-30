//! Keeps the Discord token readable only for this Windows account.

use std::ptr::{null, null_mut};
use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};

fn through(data: &mut [u8], lock: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_mut_ptr() };
    let mut to = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    unsafe {
        let ok = if lock {
            CryptProtectData(&from, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to)
        } else {
            CryptUnprotectData(&from, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to)
        };
        if ok == 0 || to.pbData.is_null() {
            return None;
        }
        let out = std::slice::from_raw_parts_mut(to.pbData, to.cbData as usize);
        let v = out.to_vec();
        out.fill(0);
        LocalFree(to.pbData.cast());
        Some(v)
    }
}

/// `s` encrypted by Windows, as hexadecimal text.
pub fn lock(s: &str) -> Option<String> {
    Some(through(&mut s.as_bytes().to_vec(), true)?.iter().map(|b| format!("{b:02x}")).collect())
}

/// None for anything this account did not lock.
pub fn unlock(hex: &str) -> Option<String> {
    let mut b = hex.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect::<Option<Vec<u8>>>()?;
    String::from_utf8(through(&mut b, false)?).ok()
}

/// A Discord token in what was pasted, without the quotes it is often copied with.
pub fn token(text: &str) -> Option<String> {
    let t = text.trim().trim_matches(['"', '\'']).trim();
    let fits = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    ((40..=200).contains(&t.len()) && t.bytes().all(fits) && t.contains('.')).then(|| t.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_and_unlocks() {
        let l = lock("made up, not a token").unwrap();
        assert!(!l.contains("made"));
        assert_eq!(unlock(&l).as_deref(), Some("made up, not a token"));
        for bad in ["", "0", "zz", "00ff", "é", &l[2..]] {
            assert_eq!(unlock(bad), None);
        }
    }

    #[test]
    fn only_takes_what_could_be_a_token() {
        let made_up = format!("{}.{}.{}", "a".repeat(24), "b".repeat(6), "c".repeat(27));
        assert_eq!(token(&format!(" \"{made_up}\"\r\n")), Some(made_up.clone()));
        for bad in ["", "hello", "https://discord.com/some/long/address/that/goes.on.and.on", &made_up.replace('.', "_"), &format!("{made_up} {made_up}")] {
            assert_eq!(token(bad), None);
        }
    }
}
