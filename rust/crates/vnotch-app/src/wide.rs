//! UTF-16 helpers for Win32 wide-string APIs.

/// Encodes `s` as a NUL-terminated UTF-16 buffer.
#[must_use]
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copies `s` into a fixed UTF-16 buffer, truncating and always NUL-terminating.
pub fn copy_into(dst: &mut [u16], s: &str) {
    let Some(max) = dst.len().checked_sub(1) else {
        return;
    };
    let mut n = 0;
    for (slot, unit) in dst.iter_mut().zip(s.encode_utf16().take(max)) {
        *slot = unit;
        n += 1;
    }
    dst[n] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_is_nul_terminated() {
        assert_eq!(wide("ab"), vec![97, 98, 0]);
    }

    #[test]
    fn copy_into_truncates_and_terminates() {
        let mut buf = [9u16; 4];
        copy_into(&mut buf, "abcdef");
        assert_eq!(buf, [97, 98, 99, 0]);
    }
}
