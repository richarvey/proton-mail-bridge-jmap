// SPDX-License-Identifier: AGPL-3.0-or-later
//! Line icons for the admin UI, drawn for this project as inline SVG so the
//! strict content security policy needs no exceptions. They are always
//! decorative: the text next to them carries the meaning.

#[derive(Clone, Copy, Debug)]
pub enum Icon {
    Alert,
    Back,
    Certificate,
    Check,
    Clock,
    Device,
    Download,
    External,
    Eye,
    EyeOff,
    Key,
    Lock,
    Mail,
    Person,
    Plus,
    SignOut,
    Sync,
    Trash,
}

impl Icon {
    const fn shapes(self) -> &'static str {
        match self {
            Icon::Alert => r#"<path d="M12 4 2.8 20h18.4z"/><path d="M12 10v4.5M12 17.3v.1"/>"#,
            Icon::Back => r#"<path d="M20 12H4M10 6l-6 6 6 6"/>"#,
            Icon::Certificate => {
                r#"<path d="M12 3l8 3v6c0 4.6-3.3 7.8-8 9-4.7-1.2-8-4.4-8-9V6z"/><path d="M8.5 12l2.5 2.5 4.5-5"/>"#
            }
            Icon::Check => {
                r#"<circle cx="12" cy="12" r="9"/><path d="M8 12.300l2.8 2.700L16 9.5"/>"#
            }
            Icon::Clock => r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.5 2"/>"#,
            Icon::Device => {
                r#"<rect x="4" y="5" width="16" height="11" rx="1.5"/><path d="M2 19.500h20"/>"#
            }
            Icon::Download => r#"<path d="M12 4v11M7 10.500l5 5 5-5M4 20h16"/>"#,
            Icon::External => {
                r#"<path d="M13 4h7v7M20 4l-9 9"/><path d="M17 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1h5"/>"#
            }
            Icon::Eye => {
                r#"<path d="M2.5 12C5 7.5 8.2 5.5 12 5.5s7 2 9.5 6.5c-2.5 4.5-5.700 6.5-9.5 6.5S5 16.5 2.5 12z"/><circle cx="12" cy="12" r="3"/>"#
            }
            Icon::EyeOff => {
                r#"<path d="M2.5 12C5 7.5 8.2 5.5 12 5.5s7 2 9.5 6.5c-2.5 4.5-5.700 6.5-9.5 6.5S5 16.5 2.5 12z"/><circle cx="12" cy="12" r="3"/><path d="M4 20 20 4"/>"#
            }
            Icon::Key => {
                r#"<circle cx="8" cy="15.5" r="4.5"/><path d="M11.3 12.3 20 3.600M16 7.600l3 3"/>"#
            }
            Icon::Lock => {
                r#"<rect x="5" y="11" width="14" height="9.5" rx="1.5"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>"#
            }
            Icon::Mail => {
                r#"<rect x="3" y="5" width="18" height="14" rx="1.5"/><path d="M3.8 6.5 12 13l8.2-6.5"/>"#
            }
            Icon::Person => {
                r#"<circle cx="12" cy="8" r="4"/><path d="M4 20.500c.8-4 4-6 8-6s7.2 2 8 6"/>"#
            }
            Icon::Plus => r#"<path d="M12 5v14M5 12h14"/>"#,
            Icon::SignOut => {
                r#"<path d="M10 4H5a1 1 0 0 0-1 1v14a1 1 0 0 0 1 1h5M10 12h11M17 8l4 4-4 4"/>"#
            }
            Icon::Sync => {
                r#"<path d="M4 11a8 8 0 0 1 14-4.300L20 9M20 4v5h-5"/><path d="M20 13a8 8 0 0 1-14 4.300L4 15M4 20v-5h5"/>"#
            }
            Icon::Trash => {
                r#"<path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5.500M14 11v5.5"/>"#
            }
        }
    }

    /// Inline SVG, hidden from assistive technology.
    #[must_use]
    pub fn svg(self) -> String {
        format!(
            r#"<svg class="icon" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">{}</svg>"#,
            self.shapes()
        )
    }
}
