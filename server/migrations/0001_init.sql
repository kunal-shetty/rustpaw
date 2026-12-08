-- Rustpaw cloud schema. Devices are anonymous: a random token (stored hashed), nothing else.
CREATE TABLE devices (
    id           BIGSERIAL PRIMARY KEY,
    token_hash   TEXT NOT NULL UNIQUE,
    app_version  TEXT NOT NULL DEFAULT '',
    os           TEXT NOT NULL DEFAULT '',
    created_day  INTEGER NOT NULL,            -- days since 1970-01-01 (UTC)
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- One row per device per day it was used: DAU and D1/D7 retention.
CREATE TABLE device_days (
    device_id BIGINT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    day       INTEGER NOT NULL,
    PRIMARY KEY (device_id, day)
);

-- The free tier counts commands (one user request, however many model calls it takes).
CREATE TABLE commands (
    device_id  BIGINT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    day        INTEGER NOT NULL,
    command_id TEXT NOT NULL,
    PRIMARY KEY (device_id, day, command_id)
);

-- Model cost per device per day, in millionths of a dollar.
CREATE TABLE usage (
    device_id         BIGINT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    day               INTEGER NOT NULL,
    calls             BIGINT NOT NULL DEFAULT 0,
    prompt_tokens     BIGINT NOT NULL DEFAULT 0,
    completion_tokens BIGINT NOT NULL DEFAULT 0,
    cost_micros       BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (device_id, day)
);

-- Feedback, opt-in heartbeats and opt-in crash reports.
CREATE TABLE reports (
    id         BIGSERIAL PRIMARY KEY,
    device_id  BIGINT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    day        INTEGER NOT NULL,
    body       JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX reports_kind_day ON reports (kind, day);
