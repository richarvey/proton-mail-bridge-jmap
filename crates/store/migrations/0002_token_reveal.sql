-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The token itself, sealed, so the dashboard can show it again (ADR 0009).
-- NULL for tokens created before this migration and for revoked ones.
ALTER TABLE tokens ADD COLUMN sealed BLOB
