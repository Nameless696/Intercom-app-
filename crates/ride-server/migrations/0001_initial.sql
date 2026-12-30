CREATE EXTENSION IF NOT EXISTS pgcrypto;

CREATE TABLE users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    display_name TEXT NOT NULL CHECK (length(trim(display_name)) BETWEEN 1 AND 80),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE groups (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 80),
    owner_id UUID NOT NULL REFERENCES users(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX groups_owner_id_idx ON groups(owner_id);

CREATE TABLE rides (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_id UUID REFERENCES groups(id) ON DELETE SET NULL,
    host_id UUID NOT NULL REFERENCES users(id),
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 80),
    status TEXT NOT NULL CHECK (status IN ('active', 'ended')),
    max_participants SMALLINT NOT NULL CHECK (max_participants BETWEEN 2 AND 50),
    max_separation_meters INTEGER NOT NULL CHECK (max_separation_meters BETWEEN 100 AND 20000),
    music_enabled BOOLEAN NOT NULL DEFAULT false,
    music_allow_all BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    ended_at TIMESTAMPTZ
);
CREATE INDEX rides_group_status_idx ON rides(group_id, status);
CREATE INDEX rides_host_status_idx ON rides(host_id, status);

CREATE TABLE ride_participants (
    ride_id UUID NOT NULL REFERENCES rides(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('host', 'rider')),
    joined_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    left_at TIMESTAMPTZ,
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    location_sharing BOOLEAN NOT NULL DEFAULT false,
    music_control_allowed BOOLEAN NOT NULL DEFAULT false,
    PRIMARY KEY (ride_id, user_id)
);
CREATE INDEX ride_participants_active_idx ON ride_participants(ride_id, joined_at)
    WHERE left_at IS NULL;
CREATE INDEX ride_participants_user_idx ON ride_participants(user_id, ride_id);

CREATE TABLE participant_locations (
    ride_id UUID NOT NULL,
    user_id UUID NOT NULL,
    latitude DOUBLE PRECISION NOT NULL CHECK (latitude BETWEEN -90 AND 90),
    longitude DOUBLE PRECISION NOT NULL CHECK (longitude BETWEEN -180 AND 180),
    accuracy_meters REAL NOT NULL CHECK (accuracy_meters BETWEEN 0 AND 100),
    recorded_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (ride_id, user_id),
    FOREIGN KEY (ride_id, user_id) REFERENCES ride_participants(ride_id, user_id) ON DELETE CASCADE
);
CREATE INDEX participant_locations_recorded_at_idx ON participant_locations(recorded_at);

CREATE TABLE ride_music_queue (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    ride_id UUID NOT NULL REFERENCES rides(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    provider_track_id TEXT NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    album TEXT,
    artwork_url TEXT,
    requested_by UUID NOT NULL,
    votes INTEGER NOT NULL DEFAULT 0 CHECK (votes >= 0),
    position BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (ride_id, requested_by) REFERENCES ride_participants(ride_id, user_id)
);
CREATE UNIQUE INDEX ride_music_queue_unique_track_idx
    ON ride_music_queue(ride_id, provider, provider_track_id);
CREATE INDEX ride_music_queue_order_idx ON ride_music_queue(ride_id, votes DESC, position);

CREATE TABLE ride_music_permissions (
    ride_id UUID NOT NULL REFERENCES rides(id) ON DELETE CASCADE,
    user_id UUID NOT NULL,
    can_control BOOLEAN NOT NULL DEFAULT false,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (ride_id, user_id),
    FOREIGN KEY (ride_id, user_id) REFERENCES ride_participants(ride_id, user_id) ON DELETE CASCADE
);
