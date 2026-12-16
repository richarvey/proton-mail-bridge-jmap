// SPDX-License-Identifier: AGPL-3.0-or-later
//! On Windows, embeds a version resource (product name, version, file
//! name), which Explorer shows under Properties and which the code-signing
//! policy checks before it will sign the exe (packaging/windows).

fn main() -> std::io::Result<()> {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set("ProductName", "Proton Mail Bridge JMAP")
            .set(
                "FileDescription",
                "Proton Mail Bridge JMAP (unofficial) tray app",
            )
            .set("OriginalFilename", "proton-mail-bridge-jmap-desktop.exe")
            .set(
                "LegalCopyright",
                "AGPL-3.0-or-later. Unofficial: not made or endorsed by Proton AG.",
            )
            .compile()?;
    }
    Ok(())
}
