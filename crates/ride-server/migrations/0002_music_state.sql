CREATE TABLE ride_music_votes (
    queue_entry_id UUID NOT NULL REFERENCES ride_music_queue(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (queue_entry_id, user_id)
);

CREATE TABLE ride_music_state (
    ride_id UUID PRIMARY KEY REFERENCES rides(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    playback_state TEXT NOT NULL CHECK (playback_state IN ('playing', 'paused', 'stopped', 'unavailable')),
    current_track JSONB,
    position_ms BIGINT NOT NULL DEFAULT 0 CHECK (position_ms >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE ride_music_command_ids (
    ride_id UUID NOT NULL REFERENCES rides(id) ON DELETE CASCADE,
    command_id UUID NOT NULL,
    requested_by UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (ride_id, command_id)
);
CREATE INDEX ride_music_command_created_idx ON ride_music_command_ids(created_at);
