CREATE TABLE ride_music_catalog (
    ride_id UUID NOT NULL REFERENCES rides(id) ON DELETE CASCADE,
    provider_track_id TEXT NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    added_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (ride_id, provider_track_id)
);

CREATE INDEX ride_music_catalog_added_idx ON ride_music_catalog(ride_id, added_at);
