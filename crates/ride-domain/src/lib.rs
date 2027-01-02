//! Shared, transport-independent motorcycle group ride rules.
//! This crate contains no HTTP handlers or database access.

use std::collections::VecDeque;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

const EARTH_RADIUS_METERS: f64 = 6_371_008.8;
const DEFAULT_STALE_AFTER_SECONDS: i64 = 45;
const MAX_ACCURACY_METERS: f64 = 5_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ParticipantId(pub Uuid);

impl ParticipantId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for ParticipantId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RideConfig {
    pub max_participants: u8,
    pub max_separation_meters: u32,
}

impl Default for RideConfig {
    fn default() -> Self {
        Self {
            max_participants: 15,
            max_separation_meters: 1_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParticipantRole {
    Host,
    Rider,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocationFix {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_meters: f64,
    pub recorded_at: DateTime<Utc>,
}

impl LocationFix {
    pub fn validate(&self) -> Result<(), RideError> {
        if !self.latitude.is_finite() || !(-90.0..=90.0).contains(&self.latitude) {
            return Err(RideError::InvalidLocation("latitude must be in [-90, 90]"));
        }
        if !self.longitude.is_finite() || !(-180.0..=180.0).contains(&self.longitude) {
            return Err(RideError::InvalidLocation(
                "longitude must be in [-180, 180]",
            ));
        }
        if !self.accuracy_meters.is_finite()
            || !(0.0..=MAX_ACCURACY_METERS).contains(&self.accuracy_meters)
        {
            return Err(RideError::InvalidLocation(
                "accuracy must be between 0 and 5000 meters",
            ));
        }
        Ok(())
    }

    pub fn age_at(&self, now: DateTime<Utc>) -> Duration {
        now.signed_duration_since(self.recorded_at)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Participant {
    pub id: ParticipantId,
    pub display_name: String,
    pub role: ParticipantRole,
    pub connected: bool,
    pub location_sharing: bool,
    pub music_control_allowed: bool,
    pub last_location: Option<LocationFix>,
    pub joined_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ride {
    pub id: Uuid,
    pub invite_code: String,
    pub invite_expires_at: DateTime<Utc>,
    pub name: String,
    pub description: String,
    pub is_public: bool,
    pub host_id: ParticipantId,
    pub config: RideConfig,
    pub music_enabled: bool,
    pub music_allow_all: bool,
    pub participants: Vec<Participant>,
    pub revision: u64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capacity {
    pub joined: usize,
    pub maximum: usize,
    pub available: usize,
    pub full: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinOutcome {
    Joined,
    AlreadyJoined,
}

impl Ride {
    pub fn create(
        name: String,
        host_name: String,
        host_id: ParticipantId,
        config: RideConfig,
        now: DateTime<Utc>,
    ) -> Result<Self, RideError> {
        validate_config(&config)?;
        validate_name(&name)?;
        validate_name(&host_name)?;
        Ok(Self {
            id: Uuid::new_v4(),
            invite_code: Uuid::new_v4().simple().to_string()[..16]
                .to_owned()
                .to_uppercase(),
            invite_expires_at: now + Duration::days(7),
            name,
            description: String::new(),
            is_public: false,
            host_id,
            config,
            music_enabled: false,
            music_allow_all: false,
            participants: vec![Participant {
                id: host_id,
                display_name: host_name,
                role: ParticipantRole::Host,
                connected: true,
                location_sharing: false,
                music_control_allowed: false,
                last_location: None,
                joined_at: now,
            }],
            revision: 1,
            updated_at: now,
        })
    }

    pub fn capacity(&self) -> Capacity {
        let joined = self.participants.len();
        let maximum = usize::from(self.config.max_participants);
        Capacity {
            joined,
            maximum,
            available: maximum.saturating_sub(joined),
            full: joined >= maximum,
        }
    }

    pub fn set_capacity(&mut self, maximum: u8, now: DateTime<Utc>) -> Result<(), RideError> {
        let updated = RideConfig {
            max_participants: maximum,
            ..self.config.clone()
        };
        validate_config(&updated)?;
        if usize::from(maximum) < self.participants.len() {
            return Err(RideError::CapacityBelowCurrentCount);
        }
        self.config = updated;
        self.touch(now);
        Ok(())
    }

    pub fn join(
        &mut self,
        participant: Participant,
        now: DateTime<Utc>,
    ) -> Result<JoinOutcome, RideError> {
        validate_name(&participant.display_name)?;
        if participant.id == self.host_id
            || self.participants.iter().any(|p| p.id == participant.id)
        {
            return Ok(JoinOutcome::AlreadyJoined);
        }
        if self.capacity().full {
            return Err(RideError::RideFull);
        }
        let participant = Participant {
            role: ParticipantRole::Rider,
            joined_at: now,
            last_location: None,
            location_sharing: false,
            music_control_allowed: false,
            ..participant
        };
        self.participants.push(participant);
        self.touch(now);
        Ok(JoinOutcome::Joined)
    }

    pub fn leave(&mut self, participant_id: ParticipantId, now: DateTime<Utc>) -> bool {
        if participant_id == self.host_id {
            return false;
        }
        let previous = self.participants.len();
        self.participants.retain(|p| p.id != participant_id);
        if self.participants.len() != previous {
            self.touch(now);
            true
        } else {
            false
        }
    }

    pub fn update_location(
        &mut self,
        participant_id: ParticipantId,
        fix: LocationFix,
        now: DateTime<Utc>,
    ) -> Result<(), RideError> {
        fix.validate()?;
        if fix.recorded_at > now + Duration::seconds(15) {
            return Err(RideError::InvalidLocation(
                "timestamp is too far in the future",
            ));
        }
        let participant = self
            .participants
            .iter_mut()
            .find(|p| p.id == participant_id)
            .ok_or(RideError::ParticipantNotFound)?;
        if !participant.location_sharing {
            return Err(RideError::LocationSharingDisabled);
        }
        if participant
            .last_location
            .as_ref()
            .is_some_and(|previous| fix.recorded_at <= previous.recorded_at)
        {
            return Err(RideError::OutOfOrderLocation);
        }
        participant.last_location = Some(fix);
        self.touch(now);
        Ok(())
    }

    pub fn set_location_sharing(
        &mut self,
        participant_id: ParticipantId,
        enabled: bool,
        now: DateTime<Utc>,
    ) -> Result<(), RideError> {
        let participant = self
            .participants
            .iter_mut()
            .find(|p| p.id == participant_id)
            .ok_or(RideError::ParticipantNotFound)?;
        participant.location_sharing = enabled;
        if !enabled {
            participant.last_location = None;
        }
        self.touch(now);
        Ok(())
    }

    fn touch(&mut self, now: DateTime<Utc>) {
        self.revision = self.revision.saturating_add(1);
        self.updated_at = now;
    }
}

fn validate_name(value: &str) -> Result<(), RideError> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 80 {
        return Err(RideError::InvalidName);
    }
    Ok(())
}

fn validate_config(config: &RideConfig) -> Result<(), RideError> {
    if !(2..=50).contains(&config.max_participants) {
        return Err(RideError::InvalidCapacity);
    }
    if !(100..=20_000).contains(&config.max_separation_meters) {
        return Err(RideError::InvalidSeparation);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DistanceEstimate {
    pub straight_line_meters: f64,
    pub uncertainty_meters: f64,
}

pub fn haversine_meters(a: &LocationFix, b: &LocationFix) -> Result<DistanceEstimate, RideError> {
    a.validate()?;
    b.validate()?;
    let lat1 = a.latitude.to_radians();
    let lat2 = b.latitude.to_radians();
    let delta_lat = (b.latitude - a.latitude).to_radians();
    let delta_lon = (b.longitude - a.longitude).to_radians();
    let haversine =
        (delta_lat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (delta_lon / 2.0).sin().powi(2);
    let angle = 2.0 * haversine.sqrt().atan2((1.0 - haversine).sqrt());
    Ok(DistanceEstimate {
        straight_line_meters: EARTH_RADIUS_METERS * angle,
        uncertainty_meters: a.accuracy_meters + b.accuracy_meters,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LocationState {
    Sharing(LocationFix),
    Stale {
        last_fix: LocationFix,
        age_seconds: i64,
    },
    Unavailable,
    NotShared,
}

pub fn location_state(
    participant: &Participant,
    now: DateTime<Utc>,
    stale_after: Duration,
) -> LocationState {
    if !participant.location_sharing {
        return LocationState::NotShared;
    }
    match &participant.last_location {
        Some(fix) if fix.age_at(now) <= stale_after => LocationState::Sharing(fix.clone()),
        Some(fix) => LocationState::Stale {
            last_fix: fix.clone(),
            age_seconds: fix.age_at(now).num_seconds().max(0),
        },
        None => LocationState::Unavailable,
    }
}

pub fn range_exceeded(distance: DistanceEstimate, threshold_meters: u32) -> bool {
    // Only alert when the reported separation exceeds the threshold after accounting
    // for both GPS accuracy radii.
    distance.straight_line_meters - distance.uncertainty_meters > f64::from(threshold_meters)
}

pub fn default_location_stale_after() -> Duration {
    Duration::seconds(DEFAULT_STALE_AFTER_SECONDS)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub provider_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub artwork_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueEntry {
    pub id: Uuid,
    pub track: Track,
    pub requested_by: ParticipantId,
    pub votes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SharedQueue {
    entries: VecDeque<QueueEntry>,
}

impl SharedQueue {
    pub fn entries(&self) -> &VecDeque<QueueEntry> {
        &self.entries
    }

    pub fn add(&mut self, track: Track, requested_by: ParticipantId) -> Result<Uuid, RideError> {
        if self
            .entries
            .iter()
            .any(|entry| entry.track.provider_id == track.provider_id)
        {
            return Err(RideError::DuplicateTrack);
        }
        let id = Uuid::new_v4();
        self.entries.push_back(QueueEntry {
            id,
            track,
            requested_by,
            votes: 0,
        });
        Ok(id)
    }

    pub fn remove(&mut self, id: Uuid) -> bool {
        let previous = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.entries.len() != previous
    }

    pub fn vote(&mut self, id: Uuid) -> Result<u32, RideError> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or(RideError::QueueEntryNotFound)?;
        entry.votes = entry.votes.saturating_add(1);
        Ok(entry.votes)
    }

    pub fn pop_next(&mut self) -> Option<QueueEntry> {
        let next = self
            .entries
            .iter()
            .enumerate()
            .max_by_key(|(index, entry)| (entry.votes, std::cmp::Reverse(*index)))
            .map(|(index, _)| index)?;
        self.entries.remove(next)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaybackState {
    Playing,
    Paused,
    Stopped,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaybackSnapshot {
    pub provider: String,
    pub state: PlaybackState,
    pub current_track: Option<Track>,
    pub position_ms: u64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaybackCommand {
    Play,
    Pause,
    Next,
    Previous,
    SeekTo(u64),
}

/// Implemented by a host-device adapter for a provider that supports these controls.
/// This trait deliberately does not imply that a provider permits every command.
pub trait MusicProvider: Send + Sync {
    fn provider_name(&self) -> &'static str;
    fn supports(&self, command: &PlaybackCommand) -> bool;
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RideError {
    #[error("ride or participant name is invalid")]
    InvalidName,
    #[error("capacity must be between 2 and 50")]
    InvalidCapacity,
    #[error("separation threshold must be between 100 and 20000 meters")]
    InvalidSeparation,
    #[error("capacity cannot be reduced below the current participant count")]
    CapacityBelowCurrentCount,
    #[error("ride is full")]
    RideFull,
    #[error("participant was not found")]
    ParticipantNotFound,
    #[error("location sharing is disabled for this participant")]
    LocationSharingDisabled,
    #[error("location update is older than the saved update")]
    OutOfOrderLocation,
    #[error("invalid location: {0}")]
    InvalidLocation(&'static str),
    #[error("track is already in the queue")]
    DuplicateTrack,
    #[error("queue entry was not found")]
    QueueEntryNotFound,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn participant(name: &str) -> Participant {
        Participant {
            id: ParticipantId::new(),
            display_name: name.to_owned(),
            role: ParticipantRole::Rider,
            connected: true,
            location_sharing: false,
            music_control_allowed: false,
            last_location: None,
            joined_at: Utc::now(),
        }
    }

    fn fix(lat: f64, lon: f64, accuracy: f64) -> LocationFix {
        LocationFix {
            latitude: lat,
            longitude: lon,
            accuracy_meters: accuracy,
            recorded_at: Utc::now(),
        }
    }

    #[test]
    fn capacity_updates_and_full_rides_reject_new_members() {
        let now = Utc::now();
        let host = ParticipantId::new();
        let config = RideConfig {
            max_participants: 2,
            max_separation_meters: 1_000,
        };
        let mut ride =
            Ride::create("Morning ride".into(), "Host".into(), host, config, now).unwrap();
        ride.join(participant("Rider 2"), now).unwrap();
        assert_eq!(ride.capacity().available, 0);
        assert!(ride.capacity().full);
        assert_eq!(
            ride.join(participant("Rider 3"), now),
            Err(RideError::RideFull)
        );
    }

    #[test]
    fn duplicate_join_does_not_inflate_count() {
        let now = Utc::now();
        let host = ParticipantId::new();
        let rider = participant("Rider");
        let mut ride = Ride::create(
            "Ride".into(),
            "Host".into(),
            host,
            RideConfig {
                max_participants: 4,
                max_separation_meters: 500,
            },
            now,
        )
        .unwrap();
        ride.join(rider.clone(), now).unwrap();
        assert_eq!(ride.join(rider, now), Ok(JoinOutcome::AlreadyJoined));
        assert_eq!(ride.capacity().joined, 2);
    }

    #[test]
    fn haversine_is_straight_line_and_range_respects_accuracy() {
        let one_degree_at_equator =
            haversine_meters(&fix(0.0, 0.0, 10.0), &fix(0.0, 1.0, 10.0)).unwrap();
        assert!((one_degree_at_equator.straight_line_meters - 111_195.0).abs() < 200.0);
        assert!(range_exceeded(
            DistanceEstimate {
                straight_line_meters: 1_040.0,
                uncertainty_meters: 30.0
            },
            1_000,
        ));
        assert!(!range_exceeded(
            DistanceEstimate {
                straight_line_meters: 1_020.0,
                uncertainty_meters: 40.0
            },
            1_000,
        ));
    }

    #[test]
    fn queue_votes_break_ties_by_earlier_position() {
        let who = ParticipantId::new();
        let track = |id: &str| Track {
            provider_id: id.into(),
            title: id.into(),
            artist: "Artist".into(),
            album: None,
            artwork_url: None,
        };
        let mut queue = SharedQueue::default();
        let first = queue.add(track("one"), who).unwrap();
        queue.add(track("two"), who).unwrap();
        queue.vote(first).unwrap();
        assert_eq!(queue.pop_next().unwrap().track.provider_id, "one");
    }
}
