# ADR 0008: Identify to Proton as `Other_<version>`

Status: accepted · 2026-12-21

## Decision
The default `x-pm-appversion` is `Other_<version>`, for example `Other_0.1.0`.
The project is named in the User-Agent:
`proton-mail-bridge-jmap/<version> (unofficial; +https://github.com/richarvey/proton-mail-bridge-jmap)`.
The header stays configurable (`--app-version`, `PMBJ_APP_VERSION`).

This amends the brief's rule that the header "identify this project". The
rule is now: the header is honest and never names or imitates a Proton app;
the project is named in the User-Agent until Proton grants a named identity.
Agreed with the project owner on 2026-12-21.

## Evidence
- Proton's Mail API refused every named form we tried (docs/risks.md R1):
  `<os>-<name>@<semver>` with 2064, because only Proton's own product names
  are valid there; `external-mail-<name>@<semver>[-channel]` with 5002 at
  login, whatever the name, version or channel. The `external-` shape is
  documented only for Drive (Proton Drive SDK README, "Operational
  requirements").
- `Other` and `Other_0.1.0` return 1000 on `/tests/ping`, `/auth/v4/modulus`
  and `/core/v4/domains/available` (2026-12-21, no account involved).
- go-proton-api issue #227 describes `Other_<SemVer>` as the format for
  non-Proton clients. Proton has not answered it. go-proton-api's fake
  server parses app versions as `<name>_<semver>`, which this fits.

## Consequences
- Proton's security page and sign-in emails show the session as "Unknown
  application" (#227). The README should say so.
- A generic identity may trigger human verification more often. We still
  print the official link and stop (decision 2).
- One #227 commenter reports `Other` is limited for some calls. Unknown for
  Mail until a real login; treat any refusal as R1 and stop.
- If Proton grants a name, switch the default and supersede this ADR.
