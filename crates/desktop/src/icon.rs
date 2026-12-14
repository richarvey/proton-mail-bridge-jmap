// SPDX-License-Identifier: AGPL-3.0-or-later
//! The tray icon, drawn in code (an envelope) so there are no binary assets.

/// RGBA pixels of a `size`×`size` envelope. `template` draws black-on-clear
/// (macOS template images adapt to the menu bar); otherwise Proton-like purple.
#[must_use]
pub fn envelope(size: u32, template: bool) -> Vec<u8> {
    let (r, g, b) = if template {
        (0, 0, 0)
    } else {
        (0x6d, 0x4a, 0xff)
    };
    let s = size as i32;
    let mut px = vec![0u8; (size * size * 4) as usize];
    let thick = (s / 16).max(1);
    let (left, right, top, bottom) = (s / 8, s - s / 8 - 1, s / 4, s - s / 4 - 1);
    let mut set = |x: i32, y: i32| {
        if (0..s).contains(&x) && (0..s).contains(&y) {
            let i = ((y * s + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&[r, g, b, 255]);
        }
    };
    for t in 0..thick {
        for x in left..=right {
            set(x, top + t);
            set(x, bottom - t);
        }
        for y in top..=bottom {
            set(left + t, y);
            set(right - t, y);
        }
    }
    // The flap: two lines from the top corners to the centre.
    let mid_x = (left + right) / 2;
    let mid_y = top + (bottom - top) / 2;
    let steps = (mid_x - left).max(1);
    for i in 0..=steps {
        let y = top + (mid_y - top) * i / steps;
        for t in 0..thick {
            set(left + i, y + t);
            set(right - i, y + t);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    #[test]
    fn has_opaque_and_clear_pixels() {
        let p = super::envelope(32, false);
        assert_eq!(p.len(), 32 * 32 * 4);
        assert!(p.chunks(4).any(|c| c[3] == 255));
        assert!(p.chunks(4).any(|c| c[3] == 0));
    }
}
