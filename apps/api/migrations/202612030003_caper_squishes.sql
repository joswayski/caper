-- Loader caper squish and dizzy-fling counters.
-- `caper_squish_totals` tracks aggregate totals per client platform (including
-- signed-out sessions), while `user_caper_squishes` tracks per-account lifetime
-- totals whenever a caller has a valid session.
CREATE TABLE caper_squish_totals (
    client text PRIMARY KEY CHECK (client IN ('ios', 'android', 'macos', 'windows', 'linux', 'web')),
    squishes bigint NOT NULL DEFAULT 0 CHECK (squishes >= 0),
    flings bigint NOT NULL DEFAULT 0 CHECK (flings >= 0),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE user_caper_squishes (
    user_id bigint PRIMARY KEY REFERENCES users (id),
    squishes bigint NOT NULL DEFAULT 0 CHECK (squishes >= 0),
    flings bigint NOT NULL DEFAULT 0 CHECK (flings >= 0),
    updated_at timestamptz NOT NULL DEFAULT now()
);
