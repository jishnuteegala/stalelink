# Changelog

All notable changes to this project will be documented in this file.

## [0.1.1] - 2026-12-05

### Features

- Accept TOML 1.1 syntax in stalelink.toml


### Bug Fixes

- Align user-facing surfaces and release docs with shipped state ([#78](https://github.com/jishnuteegala/stalelink/pull/78))

- Upgrade zip, lopdf, rustls and wrangler to clear security alerts ([#89](https://github.com/jishnuteegala/stalelink/pull/89))

- Refuse PDFs that open with an empty user password

- Move off yanked chacha20 0.10.1 and async-executor 1.14.0

- Decode character references and predefined entities in field instructions

- Reject an invalid network.user-agent at startup ([#102](https://github.com/jishnuteegala/stalelink/pull/102))

- Stop concurrent scans of a fresh cache failing with "no such table" ([#103](https://github.com/jishnuteegala/stalelink/pull/103))

- Skip URLs in Markdown code and undotted bare hosts ([#115](https://github.com/jishnuteegala/stalelink/pull/115))

- Skip VCS metadata directories

- Recheck HEAD 404 responses with GET

- Skip the soft-404 probe for site roots

- Harden auth cookies and local file handling ([#117](https://github.com/jishnuteegala/stalelink/pull/117))


### Performance

- Share one soft-404 sibling probe per directory ([#101](https://github.com/jishnuteegala/stalelink/pull/101))

- Reuse the GET fallback walk in heuristics

- Buffer report writes


### Build System

- Upgrade quick-xml to 0.42 and toml to 1.2 ([#90](https://github.com/jishnuteegala/stalelink/pull/90))


## [0.1.0] - 2026-08-07

### Features

- Scaffold workspace, core model, CLI skeleton, and CI ([#26](https://github.com/jishnuteegala/stalelink/pull/26))

- Scan tracer bullet — end-to-end link scan for text formats ([#27](https://github.com/jishnuteegala/stalelink/pull/27))

- PDF + OOXML extractors, format auto-detection ([#29](https://github.com/jishnuteegala/stalelink/pull/29))

- Local link validation, anchors, and mailto/tel syntax checks ([#30](https://github.com/jishnuteegala/stalelink/pull/30))

- Layered config (stalelink.toml + env + flags) and SQLite verdict cache ([#31](https://github.com/jishnuteegala/stalelink/pull/31))

- JSON (versioned schema) and SARIF 2.1.0 output ([#32](https://github.com/jishnuteegala/stalelink/pull/32))

- Stalelink fix for text formats - diff, --write, verify + restore ([#33](https://github.com/jishnuteegala/stalelink/pull/33))

- Stalelink fix for binary formats - PDF incremental + OOXML raw-copy rewrite ([#34](https://github.com/jishnuteegala/stalelink/pull/34))

- Auth tiers 2+3 - cookie escalation, CDP, failure UX ([#35](https://github.com/jishnuteegala/stalelink/pull/35))

- Polish + release pipeline - README, completions, release-plz + cargo-dist, channels ([#36](https://github.com/jishnuteegala/stalelink/pull/36))

- Full distribution channel matrix - brew tap, scoop, winget, nfpm, AUR, npm OIDC ([#41](https://github.com/jishnuteegala/stalelink/pull/41))

