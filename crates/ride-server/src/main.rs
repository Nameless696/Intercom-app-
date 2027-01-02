mod auth;

use std::{collections::HashSet, env};

use axum::{
    Json, Router,
    body::Body,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, Method, Request, Response, StatusCode, header, header::AUTHORIZATION},
    middleware::{self, Next},
    response::IntoResponse,
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use rand_core::{OsRng, RngCore};
use ride_domain::{
    LocationFix, Participant, ParticipantId, ParticipantRole, PlaybackCommand, PlaybackSnapshot,
    PlaybackState, Ride, RideConfig, Track,
};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::auth::{AuthKeys, Claims};

#[derive(Clone)]
struct AppState {
    pool: PgPool,
    auth: AuthKeys,
    events: broadcast::Sender<RideEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
enum RideEvent {
    ParticipantJoined {
        event_id: Uuid,
        occurred_at: DateTime<Utc>,
        ride_id: Uuid,
        user_id: Uuid,
    },
    ParticipantLeft {
        event_id: Uuid,
        occurred_at: DateTime<Utc>,
        ride_id: Uuid,
        user_id: Uuid,
    },
    HostTransferred {
        event_id: Uuid,
        occurred_at: DateTime<Utc>,
        ride_id: Uuid,
        from_user_id: Uuid,
        to_user_id: Uuid,
    },
    LocationUpdated {
        event_id: Uuid,
        occurred_at: DateTime<Utc>,
        ride_id: Uuid,
        user_id: Uuid,
    },
    MusicCommand {
        event_id: Uuid,
        occurred_at: DateTime<Utc>,
        ride_id: Uuid,
        command_id: Uuid,
        requested_by: Uuid,
        command: PlaybackCommand,
    },
    MusicChanged {
        event_id: Uuid,
        occurred_at: DateTime<Utc>,
        ride_id: Uuid,
    },
}

#[derive(Debug, Deserialize)]
struct GuestRequest {
    display_name: String,
}

#[derive(Debug, Deserialize)]
struct ProfileRequest {
    display_name: String,
}

#[derive(Debug, Serialize)]
struct AuthResponse {
    session_token: String,
    expires_in: u64,
    guest_id: Uuid,
    display_name: String,
}

#[derive(Debug, Deserialize)]
struct JoinByCodeRequest {
    invite_code: String,
}

#[derive(Debug, Deserialize)]
struct TransferHostRequest {
    participant_id: Uuid,
}

#[derive(Debug, Deserialize)]
struct CreateRide {
    name: String,
    #[serde(default)]
    description: String,
    max_participants: u8,
    max_separation_meters: u32,
    #[serde(default)]
    is_public: bool,
    #[serde(default)]
    music_enabled: bool,
    #[serde(default)]
    music_allow_all: bool,
}

#[derive(Debug, Serialize)]
struct PublicRide {
    id: Uuid,
    name: String,
    description: String,
    host_name: String,
    participants: i64,
    capacity: i16,
    available_slots: i64,
}

#[derive(Debug, Deserialize)]
struct LocationRequest {
    enabled: bool,
    fix: Option<LocationFix>,
}

#[derive(Debug, Deserialize)]
struct MusicSettingsRequest {
    enabled: bool,
    allow_all: bool,
}

#[derive(Debug, Deserialize)]
struct MusicPermissionRequest {
    allowed: bool,
}

#[derive(Debug, Deserialize)]
struct QueueAddRequest {
    provider: String,
    track: Track,
}

#[derive(Debug, Deserialize)]
struct LocalCatalogRequest {
    tracks: Vec<Track>,
}

#[derive(Debug, Serialize)]
struct LocalCatalogResponse {
    tracks: Vec<Track>,
}

#[derive(Debug, Deserialize)]
struct QueueVoteRequest {
    entry_id: Uuid,
}

#[derive(Debug, Deserialize)]
struct MusicCommandRequest {
    command_id: Uuid,
    command: PlaybackCommand,
}

#[derive(Debug, Deserialize)]
struct PlaybackReportRequest {
    provider: String,
    state: PlaybackState,
    current_track: Option<Track>,
    position_ms: u64,
}

#[derive(Debug, Serialize)]
struct QueueResponse {
    entries: Vec<QueueViewEntry>,
}

#[derive(Debug, Serialize)]
struct QueueViewEntry {
    id: Uuid,
    track: Track,
    requested_by: Uuid,
    requester_name: String,
    votes: i64,
    position: i64,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: String,
}

fn error(status: StatusCode, message: impl Into<String>) -> (StatusCode, Json<ErrorBody>) {
    (
        status,
        Json(ErrorBody {
            error: message.into(),
        }),
    )
}

fn session_token_from_headers(headers: &HeaderMap) -> Option<&str> {
    if let Some(token) = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
    {
        return Some(token);
    }
    headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .into_iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .find_map(|protocol| protocol.strip_prefix("ridevoice-auth."))
}

async fn cors(request: Request<Body>, next: Next) -> Response<Body> {
    let origin = request.headers().get(header::ORIGIN).cloned();
    let configured = env::var("RIDE_ALLOWED_ORIGINS")
        .unwrap_or_else(|_| "http://localhost:3000,http://127.0.0.1:3000".to_owned());
    let origin_value = origin.as_ref().and_then(|value| value.to_str().ok());
    let origin_allowed = is_origin_allowed(&configured, origin_value);
    let mut response = if request.method() == Method::OPTIONS {
        Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(Body::empty())
            .unwrap_or_else(|_| Response::new(Body::empty()))
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    if origin_allowed {
        if configured.trim() == "*" {
            headers.insert(
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                header::HeaderValue::from_static("*"),
            );
        } else if let Some(origin) = origin {
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
            headers.insert(header::VARY, header::HeaderValue::from_static("Origin"));
        }
    }
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        header::HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        header::HeaderValue::from_static("Authorization, Content-Type"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        header::HeaderValue::from_static("600"),
    );
    response
}

fn is_origin_allowed(configured: &str, origin: Option<&str>) -> bool {
    configured.trim() == "*"
        || origin.is_some_and(|value| {
            configured
                .split(',')
                .map(str::trim)
                .any(|allowed| allowed == value)
        })
}

fn map_domain_error(err: ride_domain::RideError) -> (StatusCode, Json<ErrorBody>) {
    let status = match err {
        ride_domain::RideError::RideFull => StatusCode::CONFLICT,
        ride_domain::RideError::ParticipantNotFound => StatusCode::NOT_FOUND,
        _ => StatusCode::BAD_REQUEST,
    };
    error(status, err.to_string())
}

async fn claims_from_headers(
    headers: &HeaderMap,
    state: &AppState,
) -> Result<Claims, (StatusCode, Json<ErrorBody>)> {
    let value = session_token_from_headers(headers)
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "bearer token required"))?;
    let claims = state
        .auth
        .verify(value)
        .map_err(|_| error(StatusCode::UNAUTHORIZED, "invalid or expired session"))?;
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM guest_sessions WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL AND expires_at > now())",
    )
    .bind(claims.sid)
    .bind(claims.sub)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "session lookup failed"))?;
    if !active {
        return Err(error(
            StatusCode::UNAUTHORIZED,
            "guest session expired or revoked",
        ));
    }
    Ok(claims)
}

fn valid_display_name(display_name: &str) -> bool {
    let name = display_name.trim();
    !name.is_empty() && name.chars().count() <= 40 && !name.chars().any(char::is_control)
}

fn valid_ride_name(ride_name: &str) -> bool {
    let name = ride_name.trim();
    !name.is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control)
}

fn new_invite_code() -> Result<String, rand_core::Error> {
    let mut bytes = [0_u8; 8];
    let mut rng = OsRng;
    rng.try_fill_bytes(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02X}")).collect())
}

fn normalize_invite_code(value: &str) -> Option<String> {
    let normalized: String = value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_uppercase())
        .collect();
    (normalized.len() == 16 && normalized.chars().all(|c| c.is_ascii_hexdigit()))
        .then_some(normalized)
}

fn is_spotify_track_uri(value: &str) -> bool {
    let track_id = value.strip_prefix("spotify:track:").or_else(|| {
        value
            .strip_prefix("https://open.spotify.com/track/")
            .and_then(|rest| rest.split(['?', '/']).next())
    });
    track_id.is_some_and(|id| id.len() == 22 && id.bytes().all(|byte| byte.is_ascii_alphanumeric()))
}

const GUEST_SESSION_SECONDS: u64 = 60 * 60 * 24 * 30;

async fn create_guest_session(
    State(state): State<AppState>,
    Json(request): Json<GuestRequest>,
) -> Result<(StatusCode, Json<AuthResponse>), (StatusCode, Json<ErrorBody>)> {
    if !valid_display_name(&request.display_name) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "display name must be 1–40 characters",
        ));
    }
    let user_id = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    let display_name = request.display_name.trim();
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    sqlx::query(
        "INSERT INTO users (id, email, password_hash, display_name) VALUES ($1, NULL, NULL, $2)",
    )
    .bind(user_id)
    .bind(display_name)
    .execute(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "could not create guest"))?;
    sqlx::query("INSERT INTO guest_sessions (id, user_id, expires_at) VALUES ($1, $2, now() + interval '30 days')")
        .bind(session_id).bind(user_id).execute(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "could not create guest session"))?;
    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not save guest session",
        )
    })?;
    let now = auth::unix_time_seconds()
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "system clock error"))?;
    let token = state
        .auth
        .issue(user_id, session_id, now, GUEST_SESSION_SECONDS)
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not issue guest session",
            )
        })?;
    Ok((
        StatusCode::CREATED,
        Json(AuthResponse {
            session_token: token,
            expires_in: GUEST_SESSION_SECONDS,
            guest_id: user_id,
            display_name: display_name.to_owned(),
        }),
    ))
}

async fn update_guest_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ProfileRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<ErrorBody>)> {
    if !valid_display_name(&request.display_name) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "display name must be 1–40 characters",
        ));
    }
    let claims = claims_from_headers(&headers, &state).await?;
    sqlx::query("UPDATE users SET display_name = $2 WHERE id = $1")
        .bind(claims.sub)
        .bind(request.display_name.trim())
        .execute(&state.pool)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "profile update failed"))?;
    Ok(Json(
        serde_json::json!({ "guest_id": claims.sub, "display_name": request.display_name.trim() }),
    ))
}

async fn revoke_guest_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    sqlx::query("UPDATE guest_sessions SET revoked_at = now() WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL")
        .bind(claims.sid).bind(claims.sub).execute(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "session revoke failed"))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateRide>,
) -> Result<(StatusCode, Json<Ride>), (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let config = RideConfig {
        max_participants: request.max_participants,
        max_separation_meters: request.max_separation_meters,
    };
    if !(2..=50).contains(&config.max_participants)
        || !(100..=20_000).contains(&config.max_separation_meters)
        || !valid_ride_name(&request.name)
        || request.description.chars().count() > 280
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "invalid ride capacity or separation threshold",
        ));
    }
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    let ride_id = Uuid::new_v4();
    let invite_code = new_invite_code().map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "secure invite generation failed",
        )
    })?;
    sqlx::query("INSERT INTO rides (id, host_id, name, description, is_public, status, max_participants, max_separation_meters, invite_code, music_enabled, music_allow_all) VALUES ($1, $2, $3, $4, $5, 'active', $6, $7, $8, $9, $10)")
        .bind(ride_id).bind(claims.sub).bind(request.name.trim()).bind(request.description.trim()).bind(request.is_public)
        .bind(i16::from(config.max_participants)).bind(config.max_separation_meters as i32).bind(&invite_code)
        .bind(request.music_enabled).bind(request.music_enabled && request.music_allow_all)
        .execute(&mut *tx).await.map_err(|_| error(StatusCode::BAD_REQUEST, "could not create ride"))?;
    sqlx::query("INSERT INTO ride_participants (ride_id, user_id, role) VALUES ($1, $2, 'host')")
        .bind(ride_id)
        .bind(claims.sub)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "could not add ride host"))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "could not save ride"))?;
    let ride = load_ride(&state.pool, ride_id).await?;
    Ok((StatusCode::CREATED, Json(ride)))
}

async fn load_ride(pool: &PgPool, ride_id: Uuid) -> Result<Ride, (StatusCode, Json<ErrorBody>)> {
    let row = sqlx::query_as::<_, (Uuid, String, i16, i32, i64, DateTime<Utc>, Uuid, bool, bool, String, String, bool, DateTime<Utc>)>(
        "SELECT id, name, max_participants, max_separation_meters, (SELECT count(*) FROM ride_participants p WHERE p.ride_id = rides.id AND p.left_at IS NULL), created_at, host_id, music_enabled, music_allow_all, invite_code, description, is_public, invite_expires_at FROM rides WHERE id = $1 AND status = 'active'",
    ).bind(ride_id).fetch_optional(pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "ride lookup failed"))?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "ride not found"))?;
    let participants = sqlx::query_as::<_, (Uuid, String, String, bool, bool, Option<f64>, Option<f64>, Option<f32>, Option<DateTime<Utc>>, DateTime<Utc>, bool)>(
        "SELECT p.user_id, u.display_name, p.role, (p.last_seen_at > now() - interval '60 seconds'), p.location_sharing, l.latitude, l.longitude, l.accuracy_meters, l.recorded_at, p.joined_at, COALESCE(mp.can_control, false) FROM ride_participants p JOIN users u ON u.id = p.user_id LEFT JOIN participant_locations l ON l.ride_id = p.ride_id AND l.user_id = p.user_id LEFT JOIN ride_music_permissions mp ON mp.ride_id = p.ride_id AND mp.user_id = p.user_id WHERE p.ride_id = $1 AND p.left_at IS NULL ORDER BY p.role DESC, p.joined_at",
    ).bind(ride_id).fetch_all(pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "participant lookup failed"))?;
    let people = participants
        .into_iter()
        .map(|p| Participant {
            id: ParticipantId(p.0),
            display_name: p.1,
            role: if p.2 == "host" {
                ParticipantRole::Host
            } else {
                ParticipantRole::Rider
            },
            connected: p.3,
            location_sharing: p.4,
            music_control_allowed: p.10,
            last_location: p.5.zip(p.6).zip(p.7).zip(p.8).map(
                |(((latitude, longitude), accuracy_meters), recorded_at)| LocationFix {
                    latitude,
                    longitude,
                    accuracy_meters: f64::from(accuracy_meters),
                    recorded_at,
                },
            ),
            joined_at: p.9,
        })
        .collect();
    let updated_at = sqlx::query_scalar::<_, DateTime<Utc>>("SELECT GREATEST(created_at, COALESCE((SELECT max(last_seen_at) FROM ride_participants WHERE ride_id = $1), created_at)) FROM rides WHERE id = $1")
        .bind(ride_id).fetch_one(pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "ride timestamp lookup failed"))?;
    let ride = Ride {
        id: row.0,
        invite_code: row.9,
        invite_expires_at: row.12,
        name: row.1,
        description: row.10,
        is_public: row.11,
        host_id: ParticipantId(row.6),
        config: RideConfig {
            max_participants: row.2.clamp(2, 50) as u8,
            max_separation_meters: row.3.clamp(100, 20_000) as u32,
        },
        music_enabled: row.7,
        music_allow_all: row.8,
        participants: people,
        revision: row.4 as u64,
        updated_at,
    };
    Ok(ride)
}

async fn get_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<Json<Ride>, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let member: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    if !member {
        return Err(error(
            StatusCode::FORBIDDEN,
            "active ride membership required",
        ));
    }
    sqlx::query("UPDATE ride_participants SET last_seen_at=now() WHERE ride_id=$1 AND user_id=$2 AND left_at IS NULL")
        .bind(ride_id)
        .bind(claims.sub)
        .execute(&state.pool)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "presence update failed"))?;
    Ok(Json(load_ride(&state.pool, ride_id).await?))
}

async fn list_public_rides(
    State(state): State<AppState>,
) -> Result<Json<Vec<PublicRide>>, (StatusCode, Json<ErrorBody>)> {
    let rows = sqlx::query_as::<_, (Uuid, String, String, String, i64, i16)>(
        "SELECT r.id, r.name, r.description, u.display_name, (SELECT count(*) FROM ride_participants p WHERE p.ride_id = r.id AND p.left_at IS NULL), r.max_participants FROM rides r JOIN users u ON u.id = r.host_id WHERE r.status = 'active' AND r.is_public = true ORDER BY r.created_at DESC LIMIT 100",
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "public rides unavailable"))?;
    Ok(Json(
        rows.into_iter()
            .map(|row| PublicRide {
                id: row.0,
                name: row.1,
                description: row.2,
                host_name: row.3,
                participants: row.4,
                capacity: row.5,
                available_slots: i64::from(row.5).saturating_sub(row.4),
            })
            .collect(),
    ))
}

async fn join_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<Json<Ride>, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    join_ride_for_user(&state, ride_id, claims.sub)
        .await
        .map(Json)
}

async fn join_by_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<JoinByCodeRequest>,
) -> Result<Json<Ride>, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let Some(normalized) = normalize_invite_code(&request.invite_code) else {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "enter the 16-character hexadecimal ride code",
        ));
    };
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, 0))")
        .bind(claims.sub.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "join throttling unavailable",
            )
        })?;
    sqlx::query("DELETE FROM ride_join_attempts WHERE user_id = $1 AND attempted_at < now() - interval '1 hour'")
        .bind(claims.sub).execute(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "join throttling unavailable"))?;
    let recent: i64 = sqlx::query_scalar("SELECT count(*) FROM ride_join_attempts WHERE user_id = $1 AND attempted_at > now() - interval '1 minute'")
        .bind(claims.sub).fetch_one(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "join throttling unavailable"))?;
    if recent >= 10 {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many code attempts; wait a minute and try again",
        ));
    }
    sqlx::query("INSERT INTO ride_join_attempts (user_id) VALUES ($1)")
        .bind(claims.sub)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "join throttling unavailable",
            )
        })?;
    let ride_id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM rides WHERE invite_code = $1 AND status = 'active' AND invite_expires_at > now()")
            .bind(normalized)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "ride lookup failed"))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "could not check invite"))?;
    let ride_id = ride_id.ok_or_else(|| {
        error(
            StatusCode::NOT_FOUND,
            "ride code not found or ride has ended",
        )
    })?;
    join_ride_for_user(&state, ride_id, claims.sub)
        .await
        .map(Json)
}

async fn join_ride_for_user(
    state: &AppState,
    ride_id: Uuid,
    user_id: Uuid,
) -> Result<Ride, (StatusCode, Json<ErrorBody>)> {
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    let ride = sqlx::query_as::<_, (i16, String)>(
        "SELECT max_participants, status FROM rides WHERE id = $1 FOR UPDATE",
    )
    .bind(ride_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "ride lookup failed"))?
    .ok_or_else(|| error(StatusCode::NOT_FOUND, "ride not found"))?;
    if ride.1 != "active" {
        return Err(error(StatusCode::CONFLICT, "ride has ended"));
    }
    let existing: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL)")
        .bind(ride_id).bind(user_id).fetch_one(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "membership lookup failed"))?;
    if !existing {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM ride_participants WHERE ride_id = $1 AND left_at IS NULL",
        )
        .bind(ride_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "capacity lookup failed"))?;
        if count >= i64::from(ride.0) {
            return Err(error(StatusCode::CONFLICT, "ride is full"));
        }
        sqlx::query("INSERT INTO ride_participants (ride_id, user_id, role) VALUES ($1, $2, 'rider') ON CONFLICT (ride_id, user_id) DO UPDATE SET left_at = NULL, joined_at = now(), last_seen_at = now(), location_sharing = false, music_control_allowed = false")
            .bind(ride_id).bind(user_id).execute(&mut *tx).await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "join failed"))?;
        sqlx::query("DELETE FROM participant_locations WHERE ride_id=$1 AND user_id=$2")
            .bind(ride_id)
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| {
                error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "old location cleanup failed",
                )
            })?;
    }
    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not save membership",
        )
    })?;
    if !existing {
        let _ = state.events.send(RideEvent::ParticipantJoined {
            event_id: Uuid::new_v4(),
            occurred_at: Utc::now(),
            ride_id,
            user_id,
        });
    }
    load_ride(&state.pool, ride_id).await
}

async fn leave_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let role: Option<String> = sqlx::query_scalar("SELECT role FROM ride_participants WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL")
        .bind(ride_id).bind(claims.sub).fetch_optional(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    let role = role.ok_or_else(|| error(StatusCode::NOT_FOUND, "active participant not found"))?;
    if role == "host" {
        return Err(error(StatusCode::FORBIDDEN, "host must end the ride"));
    }
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "leave failed"))?;
    sqlx::query("UPDATE ride_participants SET left_at = now(), location_sharing = false WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL")
        .bind(ride_id).bind(claims.sub).execute(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "leave failed"))?;
    sqlx::query("DELETE FROM participant_locations WHERE ride_id=$1 AND user_id=$2")
        .bind(ride_id)
        .bind(claims.sub)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "location cleanup failed"))?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "leave failed"))?;
    let _ = state.events.send(RideEvent::ParticipantLeft {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
        user_id: claims.sub,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_participant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((ride_id, participant_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    let host_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT host_id FROM rides WHERE id = $1 AND status = 'active' FOR UPDATE",
    )
    .bind(ride_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "ride lookup failed"))?;
    let host_id = host_id.ok_or_else(|| error(StatusCode::NOT_FOUND, "active ride not found"))?;
    if host_id != claims.sub {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the host can remove participants",
        ));
    }
    if participant_id == host_id {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "host cannot remove themselves",
        ));
    }
    let result = sqlx::query("UPDATE ride_participants SET left_at = now(), location_sharing = false WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL")
        .bind(ride_id)
        .bind(participant_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "participant removal failed"))?;
    if result.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "active participant not found"));
    }
    sqlx::query("DELETE FROM participant_locations WHERE ride_id=$1 AND user_id=$2")
        .bind(ride_id)
        .bind(participant_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "location cleanup failed"))?;
    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not save participant removal",
        )
    })?;
    let _ = state.events.send(RideEvent::ParticipantLeft {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
        user_id: participant_id,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn transfer_host(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<TransferHostRequest>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    if request.participant_id == claims.sub {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "choose another active rider",
        ));
    }
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    let current_host: Option<Uuid> = sqlx::query_scalar(
        "SELECT host_id FROM rides WHERE id = $1 AND status = 'active' FOR UPDATE",
    )
    .bind(ride_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "ride lookup failed"))?;
    if current_host != Some(claims.sub) {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the ride host can transfer host control",
        ));
    }
    let target_active: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL)")
        .bind(ride_id).bind(request.participant_id).fetch_one(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "participant lookup failed"))?;
    if !target_active {
        return Err(error(StatusCode::NOT_FOUND, "active rider not found"));
    }
    sqlx::query("UPDATE ride_participants SET role = CASE WHEN user_id = $2 THEN 'host' ELSE 'rider' END WHERE ride_id = $1 AND user_id IN ($2, $3) AND left_at IS NULL")
        .bind(ride_id).bind(request.participant_id).bind(claims.sub).execute(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "host transfer failed"))?;
    sqlx::query("UPDATE rides SET host_id = $2 WHERE id = $1")
        .bind(ride_id)
        .bind(request.participant_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "host transfer failed"))?;
    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not save host transfer",
        )
    })?;
    let _ = state.events.send(RideEvent::HostTransferred {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
        from_user_id: claims.sub,
        to_user_id: request.participant_id,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn end_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    let result = sqlx::query("UPDATE rides SET status = 'ended', ended_at = now() WHERE id = $1 AND host_id = $2 AND status = 'active'")
        .bind(ride_id)
        .bind(claims.sub)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "ride end failed"))?;
    if result.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "active hosted ride not found"));
    }
    sqlx::query("UPDATE ride_participants SET left_at = now(), location_sharing = false WHERE ride_id = $1 AND left_at IS NULL")
        .bind(ride_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "could not close participants"))?;
    sqlx::query("DELETE FROM participant_locations WHERE ride_id=$1")
        .bind(ride_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not clear ride locations",
            )
        })?;
    sqlx::query("DELETE FROM ride_music_queue WHERE ride_id=$1")
        .bind(ride_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not clear music queue",
            )
        })?;
    sqlx::query("DELETE FROM ride_music_state WHERE ride_id=$1")
        .bind(ride_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not clear music state",
            )
        })?;
    sqlx::query("DELETE FROM ride_music_catalog WHERE ride_id=$1")
        .bind(ride_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not clear music catalog",
            )
        })?;
    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not commit ride end",
        )
    })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn update_location(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<LocationRequest>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let active: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    if !active {
        return Err(error(
            StatusCode::FORBIDDEN,
            "active ride membership required",
        ));
    }
    if let Some(fix) = request.fix {
        if !request.enabled {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "location sharing is disabled",
            ));
        }
        fix.validate().map_err(map_domain_error)?;
        let now = Utc::now();
        if fix.recorded_at > now + chrono::Duration::seconds(15)
            || fix.recorded_at < now - chrono::Duration::seconds(120)
        {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "location timestamp is outside the accepted window",
            ));
        }
        sqlx::query("INSERT INTO participant_locations (ride_id, user_id, latitude, longitude, accuracy_meters, recorded_at) VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT (ride_id,user_id) DO UPDATE SET latitude=EXCLUDED.latitude, longitude=EXCLUDED.longitude, accuracy_meters=EXCLUDED.accuracy_meters, recorded_at=EXCLUDED.recorded_at WHERE participant_locations.recorded_at < EXCLUDED.recorded_at")
            .bind(ride_id).bind(claims.sub).bind(fix.latitude).bind(fix.longitude).bind(fix.accuracy_meters as f32).bind(fix.recorded_at)
            .execute(&state.pool).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "location save failed"))?;
    }
    sqlx::query("UPDATE ride_participants SET location_sharing = $3, last_seen_at = now() WHERE ride_id = $1 AND user_id = $2")
        .bind(ride_id).bind(claims.sub).bind(request.enabled).execute(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "consent update failed"))?;
    if !request.enabled {
        sqlx::query("DELETE FROM participant_locations WHERE ride_id = $1 AND user_id = $2")
            .bind(ride_id)
            .bind(claims.sub)
            .execute(&state.pool)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "location delete failed"))?;
    }
    let _ = state.events.send(RideEvent::LocationUpdated {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
        user_id: claims.sub,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn music_controller(
    pool: &PgPool,
    ride_id: Uuid,
    user_id: Uuid,
) -> Result<bool, (StatusCode, Json<ErrorBody>)> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM rides r JOIN ride_participants p ON p.ride_id=r.id \
         AND p.user_id=$2 AND p.left_at IS NULL LEFT JOIN ride_music_permissions mp \
         ON mp.ride_id=r.id AND mp.user_id=p.user_id WHERE r.id=$1 AND r.status='active' \
         AND r.music_enabled AND (r.host_id=$2 OR r.music_allow_all OR COALESCE(mp.can_control,false)))",
    )
    .bind(ride_id)
    .bind(user_id)
    .fetch_one(pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music permission check failed"))
}

async fn update_music_settings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<MusicSettingsRequest>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let result = sqlx::query("UPDATE rides SET music_enabled=$3, music_allow_all=($3 AND $4) WHERE id=$1 AND host_id=$2 AND status='active'")
        .bind(ride_id).bind(claims.sub).bind(request.enabled).bind(request.allow_all)
        .execute(&state.pool).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music settings update failed"))?;
    if result.rows_affected() == 0 {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the active ride host can change music settings",
        ));
    }
    let _ = state.events.send(RideEvent::MusicChanged {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn set_music_permission(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((ride_id, participant_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<MusicPermissionRequest>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let host: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM rides WHERE id=$1 AND host_id=$2 AND status='active' AND music_enabled)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music permission update failed"))?;
    if !host {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the active host can manage music permissions",
        ));
    }
    let result = sqlx::query("INSERT INTO ride_music_permissions (ride_id,user_id,can_control) SELECT $1,$2,$3 WHERE EXISTS (SELECT 1 FROM ride_participants WHERE ride_id=$1 AND user_id=$2 AND left_at IS NULL) ON CONFLICT (ride_id,user_id) DO UPDATE SET can_control=EXCLUDED.can_control, updated_at=now()")
        .bind(ride_id).bind(participant_id).bind(request.allowed).execute(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music permission update failed"))?;
    if result.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "active participant not found"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn get_local_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<Json<LocalCatalogResponse>, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let member: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id=$1 AND user_id=$2 AND left_at IS NULL)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music catalog lookup failed"))?;
    if !member {
        return Err(error(
            StatusCode::FORBIDDEN,
            "active ride membership required",
        ));
    }
    let rows = sqlx::query_as::<_, (String, String, String)>("SELECT provider_track_id,title,artist FROM ride_music_catalog WHERE ride_id=$1 ORDER BY added_at,provider_track_id")
        .bind(ride_id).fetch_all(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music catalog lookup failed"))?;
    Ok(Json(LocalCatalogResponse {
        tracks: rows
            .into_iter()
            .map(|row| Track {
                provider_id: row.0,
                title: row.1,
                artist: row.2,
                album: None,
                artwork_url: None,
            })
            .collect(),
    }))
}

async fn publish_local_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<LocalCatalogRequest>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let host: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM rides WHERE id=$1 AND host_id=$2 AND status='active')",
    )
    .bind(ride_id)
    .bind(claims.sub)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "music catalog update failed",
        )
    })?;
    if !host {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the active ride host can publish local tracks",
        ));
    }
    if request.tracks.len() > 100 {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "local catalog is limited to 100 tracks",
        ));
    }
    let mut seen_ids = HashSet::with_capacity(request.tracks.len());
    for track in &request.tracks {
        if track.provider_id.trim().is_empty()
            || track.provider_id.len() > 100
            || track.title.trim().is_empty()
            || track.title.len() > 300
            || track.artist.trim().is_empty()
            || track.artist.len() > 300
        {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "invalid local track metadata",
            ));
        }
        if !seen_ids.insert(track.provider_id.as_str()) {
            return Err(error(StatusCode::BAD_REQUEST, "duplicate local track ID"));
        }
    }
    let mut tx = state.pool.begin().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "music catalog update failed",
        )
    })?;
    sqlx::query("DELETE FROM ride_music_queue WHERE ride_id=$1 AND provider='local_device'")
        .bind(ride_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "music catalog update failed",
            )
        })?;
    sqlx::query("DELETE FROM ride_music_catalog WHERE ride_id=$1")
        .bind(ride_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "music catalog update failed",
            )
        })?;
    for track in request.tracks {
        sqlx::query("INSERT INTO ride_music_catalog (ride_id,provider_track_id,title,artist) VALUES ($1,$2,$3,$4)")
            .bind(ride_id).bind(track.provider_id).bind(track.title).bind(track.artist).execute(&mut *tx).await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music catalog update failed"))?;
    }
    tx.commit().await.map_err(|_| {
        error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "music catalog update failed",
        )
    })?;
    let _ = state.events.send(RideEvent::MusicChanged {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn add_queue_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<QueueAddRequest>,
) -> Result<(StatusCode, Json<Uuid>), (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    if !music_controller(&state.pool, ride_id, claims.sub).await? {
        return Err(error(
            StatusCode::FORBIDDEN,
            "music control is disabled or not permitted",
        ));
    }
    let track = request.track;
    if request.provider.trim().is_empty()
        || request.provider.len() > 80
        || track.provider_id.trim().is_empty()
        || track.provider_id.len() > 300
        || track.title.trim().is_empty()
        || track.title.len() > 300
        || track.artist.trim().is_empty()
        || track.artist.len() > 300
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid track metadata"));
    }
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "queue update failed"))?;
    let active_ride: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM rides WHERE id=$1 AND status='active' FOR UPDATE")
            .bind(ride_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "queue update failed"))?;
    if active_ride.is_none() {
        return Err(error(StatusCode::NOT_FOUND, "active ride not found"));
    }
    let still_allowed: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM rides r JOIN ride_participants p ON p.ride_id=r.id AND p.user_id=$2 AND p.left_at IS NULL LEFT JOIN ride_music_permissions mp ON mp.ride_id=r.id AND mp.user_id=p.user_id WHERE r.id=$1 AND r.status='active' AND r.music_enabled AND (r.host_id=$2 OR r.music_allow_all OR COALESCE(mp.can_control,false)))")
        .bind(ride_id)
        .bind(claims.sub)
        .fetch_one(&mut *tx)
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music permission check failed"))?;
    if !still_allowed {
        return Err(error(
            StatusCode::FORBIDDEN,
            "music control is disabled or not permitted",
        ));
    }
    match request.provider.as_str() {
        "local_device" => {
            let published: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_music_catalog WHERE ride_id=$1 AND provider_track_id=$2 AND title=$3 AND artist=$4)")
                .bind(ride_id).bind(&track.provider_id).bind(&track.title).bind(&track.artist)
                .fetch_one(&mut *tx).await
                .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "music catalog validation failed"))?;
            if !published {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "track is not in the host's local catalog",
                ));
            }
        }
        "spotify" if !is_spotify_track_uri(&track.provider_id) => {
            return Err(error(
                StatusCode::BAD_REQUEST,
                "Spotify tracks must use a valid Spotify track link or URI",
            ));
        }
        "spotify" => {}
        _ => {
            return Err(error(StatusCode::BAD_REQUEST, "unsupported music provider"));
        }
    }
    let id: Uuid = sqlx::query_scalar("INSERT INTO ride_music_queue (ride_id,provider,provider_track_id,title,artist,album,artwork_url,requested_by,position) SELECT $1,$2,$3,$4,$5,$6,$7,$8,COALESCE((SELECT max(position)+1 FROM ride_music_queue WHERE ride_id=$1),1) RETURNING id")
        .bind(ride_id).bind(request.provider).bind(track.provider_id).bind(track.title).bind(track.artist)
        .bind(track.album).bind(track.artwork_url).bind(claims.sub).fetch_one(&mut *tx).await
        .map_err(|err| if err.as_database_error().is_some_and(|db| db.is_unique_violation()) {
            error(StatusCode::CONFLICT, "track is already queued")
        } else { error(StatusCode::INTERNAL_SERVER_ERROR, "queue update failed") })?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "queue update failed"))?;
    let _ = state.events.send(RideEvent::MusicChanged {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
    });
    Ok((StatusCode::CREATED, Json(id)))
}

async fn get_queue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<Json<QueueResponse>, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let member: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id=$1 AND user_id=$2 AND left_at IS NULL)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "queue lookup failed"))?;
    if !member {
        return Err(error(
            StatusCode::FORBIDDEN,
            "active ride membership required",
        ));
    }
    let rows = sqlx::query_as::<_, (Uuid, String, String, String, Option<String>, Option<String>, Uuid, String, i64, i64)>(
        "SELECT q.id,q.provider_track_id,q.title,q.artist,q.album,q.artwork_url,q.requested_by,u.display_name,q.votes,q.position FROM ride_music_queue q JOIN users u ON u.id=q.requested_by WHERE q.ride_id=$1 ORDER BY q.votes DESC,q.position",
    ).bind(ride_id).fetch_all(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "queue lookup failed"))?;
    Ok(Json(QueueResponse {
        entries: rows
            .into_iter()
            .map(|r| QueueViewEntry {
                id: r.0,
                track: Track {
                    provider_id: r.1,
                    title: r.2,
                    artist: r.3,
                    album: r.4,
                    artwork_url: r.5,
                },
                requested_by: r.6,
                requester_name: r.7,
                votes: r.8,
                position: r.9,
            })
            .collect(),
    }))
}

async fn remove_queue_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((ride_id, entry_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    if !music_controller(&state.pool, ride_id, claims.sub).await? {
        return Err(error(
            StatusCode::FORBIDDEN,
            "music control is disabled or not permitted",
        ));
    }
    let result =
        sqlx::query("DELETE FROM ride_music_queue WHERE id=$1 AND ride_id=$2 AND (requested_by=$3 OR EXISTS (SELECT 1 FROM rides WHERE id=$2 AND host_id=$3))")
            .bind(entry_id)
            .bind(ride_id)
            .bind(claims.sub)
            .execute(&state.pool)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "queue removal failed"))?;
    if result.rows_affected() == 0 {
        return Err(error(StatusCode::NOT_FOUND, "queue entry was not found"));
    }
    let _ = state.events.send(RideEvent::MusicChanged {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn vote_queue_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<QueueVoteRequest>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    if !music_controller(&state.pool, ride_id, claims.sub).await? {
        return Err(error(
            StatusCode::FORBIDDEN,
            "music control is disabled or not permitted",
        ));
    }
    let mut tx = state
        .pool
        .begin()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "vote failed"))?;
    let result = sqlx::query("INSERT INTO ride_music_votes (queue_entry_id,user_id) SELECT $1,$2 WHERE EXISTS (SELECT 1 FROM ride_music_queue WHERE id=$1 AND ride_id=$3) ON CONFLICT DO NOTHING")
        .bind(request.entry_id).bind(claims.sub).bind(ride_id).execute(&mut *tx).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "vote failed"))?;
    if result.rows_affected() == 0 {
        return Err(error(
            StatusCode::CONFLICT,
            "entry missing or already voted",
        ));
    }
    sqlx::query("UPDATE ride_music_queue SET votes=votes+1 WHERE id=$1 AND ride_id=$2")
        .bind(request.entry_id)
        .bind(ride_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "vote count update failed",
            )
        })?;
    tx.commit()
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "vote commit failed"))?;
    let _ = state.events.send(RideEvent::MusicChanged {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn send_music_command(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<MusicCommandRequest>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    if !music_controller(&state.pool, ride_id, claims.sub).await? {
        return Err(error(
            StatusCode::FORBIDDEN,
            "music control is disabled or not permitted",
        ));
    }
    let result = sqlx::query("INSERT INTO ride_music_command_ids (ride_id,command_id,requested_by) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING")
        .bind(ride_id).bind(request.command_id).bind(claims.sub).execute(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "command failed"))?;
    if result.rows_affected() == 0 {
        return Ok(StatusCode::ACCEPTED);
    }
    let _ = state.events.send(RideEvent::MusicCommand {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
        command_id: request.command_id,
        requested_by: claims.sub,
        command: request.command,
    });
    Ok(StatusCode::ACCEPTED)
}

async fn report_playback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<PlaybackReportRequest>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let host: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM rides WHERE id=$1 AND host_id=$2 AND status='active' AND music_enabled)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "playback report failed"))?;
    if !host {
        return Err(error(
            StatusCode::FORBIDDEN,
            "only the active host can report playback",
        ));
    }
    if request.provider.trim().is_empty()
        || request.provider.len() > 80
        || request.position_ms > i64::MAX as u64
    {
        return Err(error(StatusCode::BAD_REQUEST, "invalid playback state"));
    }
    let state_name = match request.state {
        PlaybackState::Playing => "playing",
        PlaybackState::Paused => "paused",
        PlaybackState::Stopped => "stopped",
        PlaybackState::Unavailable => "unavailable",
    };
    let track_json = request
        .current_track
        .map(serde_json::to_value)
        .transpose()
        .map_err(|_| error(StatusCode::BAD_REQUEST, "invalid track metadata"))?;
    sqlx::query("INSERT INTO ride_music_state (ride_id,provider,playback_state,current_track,position_ms,updated_at) VALUES ($1,$2,$3,$4,$5,now()) ON CONFLICT (ride_id) DO UPDATE SET provider=EXCLUDED.provider,playback_state=EXCLUDED.playback_state,current_track=EXCLUDED.current_track,position_ms=EXCLUDED.position_ms,updated_at=now()")
        .bind(ride_id).bind(request.provider).bind(state_name).bind(track_json).bind(request.position_ms as i64)
        .execute(&state.pool).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "playback state save failed"))?;
    let _ = state.events.send(RideEvent::MusicChanged {
        event_id: Uuid::new_v4(),
        occurred_at: Utc::now(),
        ride_id,
    });
    Ok(StatusCode::NO_CONTENT)
}

async fn get_playback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<Json<PlaybackSnapshot>, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state).await?;
    let member: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id=$1 AND user_id=$2 AND left_at IS NULL)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "playback lookup failed"))?;
    if !member {
        return Err(error(
            StatusCode::FORBIDDEN,
            "active ride membership required",
        ));
    }
    let row = sqlx::query_as::<_, (String, String, Option<serde_json::Value>, i64, DateTime<Utc>)>(
        "SELECT provider,playback_state,current_track,position_ms,updated_at FROM ride_music_state WHERE ride_id=$1",
    ).bind(ride_id).fetch_optional(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "playback lookup failed"))?
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "host has not reported playback state"))?;
    let state = match row.1.as_str() {
        "playing" => PlaybackState::Playing,
        "paused" => PlaybackState::Paused,
        "stopped" => PlaybackState::Stopped,
        _ => PlaybackState::Unavailable,
    };
    let track = row
        .2
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "invalid stored track"))?;
    Ok(Json(PlaybackSnapshot {
        provider: row.0,
        state,
        current_track: track,
        position_ms: row.3.max(0) as u64,
        updated_at: row.4,
    }))
}

async fn websocket(
    Path(ride_id): Path<Uuid>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, Json<ErrorBody>)> {
    let allowed_origins = env::var("RIDE_ALLOWED_ORIGINS")
        .unwrap_or_else(|_| "http://localhost:3000,http://127.0.0.1:3000".to_owned());
    if headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|origin| !is_origin_allowed(&allowed_origins, Some(origin)))
    {
        return Err(error(StatusCode::FORBIDDEN, "web origin is not allowed"));
    }
    let claims = claims_from_headers(&headers, &state).await?;
    let member: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    if !member {
        return Err(error(
            StatusCode::FORBIDDEN,
            "active ride membership required",
        ));
    }
    Ok(ws.on_upgrade(move |socket| websocket_session(socket, state, ride_id)))
}

async fn websocket_session(mut socket: WebSocket, state: AppState, ride_id: Uuid) {
    let mut receiver = state.events.subscribe();
    loop {
        match receiver.recv().await {
            Ok(event) => {
                let belongs = match &event {
                    RideEvent::ParticipantJoined { ride_id: id, .. }
                    | RideEvent::ParticipantLeft { ride_id: id, .. }
                    | RideEvent::LocationUpdated { ride_id: id, .. }
                    | RideEvent::HostTransferred { ride_id: id, .. }
                    | RideEvent::MusicCommand { ride_id: id, .. }
                    | RideEvent::MusicChanged { ride_id: id, .. } => *id == ride_id,
                };
                if !belongs {
                    continue;
                }
                if let Ok(text) = serde_json::to_string(&event) {
                    if socket.send(Message::Text(text.into())).await.is_err() {
                        break;
                    }
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                let msg = serde_json::json!({"type":"resync_required"}).to_string();
                if socket.send(Message::Text(msg.into())).await.is_err() {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
}

async fn health(State(state): State<AppState>) -> Result<&'static str, StatusCode> {
    sqlx::query("SELECT 1")
        .execute(&state.pool)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok("ok")
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let database_url = env::var("DATABASE_URL")?;
    let jwt_secret = env::var("JWT_SECRET")?;
    if jwt_secret.len() < 32 {
        return Err("JWT_SECRET must contain at least 32 bytes".into());
    }
    let pool = PgPoolOptions::new()
        .max_connections(20)
        .connect(&database_url)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    let (events, _) = broadcast::channel(2048);
    let state = AppState {
        pool,
        auth: AuthKeys::new(jwt_secret.as_bytes()),
        events,
    };
    let app = Router::new()
        .route("/health", get(health))
        .route(
            "/api/guest/session",
            post(create_guest_session).delete(revoke_guest_session),
        )
        .route("/api/guest/profile", post(update_guest_profile))
        .route("/api/rides", post(create_ride))
        .route("/api/rides/public", get(list_public_rides))
        .route("/api/rides/join", post(join_by_code))
        .route("/api/rides/{ride_id}", get(get_ride))
        .route("/api/rides/{ride_id}/participants", post(join_ride))
        .route("/api/rides/{ride_id}/leave", post(leave_ride))
        .route(
            "/api/rides/{ride_id}/participants/{participant_id}",
            axum::routing::delete(remove_participant),
        )
        .route("/api/rides/{ride_id}/host", post(transfer_host))
        .route("/api/rides/{ride_id}/end", post(end_ride))
        .route("/api/rides/{ride_id}/location", post(update_location))
        .route(
            "/api/rides/{ride_id}/music/settings",
            post(update_music_settings),
        )
        .route(
            "/api/rides/{ride_id}/music/permissions/{participant_id}",
            post(set_music_permission),
        )
        .route(
            "/api/rides/{ride_id}/music/local-catalog",
            get(get_local_catalog).put(publish_local_catalog),
        )
        .route(
            "/api/rides/{ride_id}/music/queue",
            get(get_queue).post(add_queue_entry),
        )
        .route(
            "/api/rides/{ride_id}/music/queue/{entry_id}",
            axum::routing::delete(remove_queue_entry),
        )
        .route("/api/rides/{ride_id}/music/vote", post(vote_queue_entry))
        .route(
            "/api/rides/{ride_id}/music/command",
            post(send_music_command),
        )
        .route(
            "/api/rides/{ride_id}/music/playback",
            get(get_playback).post(report_playback),
        )
        .route("/api/rides/{ride_id}/events", get(websocket))
        .layer(middleware::from_fn(cors))
        .with_state(state);
    let address = env::var("RIDE_SERVER_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_owned());
    let listener = tokio::net::TcpListener::bind(&address).await?;
    tracing::info!(%address, "Rust ride service is listening");
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_codes_have_64_bits_and_normalize_for_typing() {
        let code = new_invite_code().unwrap();
        assert_eq!(code.len(), 16);
        assert!(
            code.chars()
                .all(|character| character.is_ascii_hexdigit() && !character.is_ascii_lowercase())
        );
        assert_eq!(
            normalize_invite_code(&format!(
                "{}-{}-{}-{}",
                &code[0..4],
                &code[4..8],
                &code[8..12],
                &code[12..16]
            )),
            Some(code)
        );
        assert_eq!(normalize_invite_code("too-short"), None);
    }

    #[test]
    fn spotify_track_links_and_uris_are_validated() {
        assert!(is_spotify_track_uri("spotify:track:4iV5W9uYEdYUVa79Axb7Rh"));
        assert!(is_spotify_track_uri(
            "https://open.spotify.com/track/4iV5W9uYEdYUVa79Axb7Rh?si=test"
        ));
        assert!(!is_spotify_track_uri(
            "spotify:album:4iV5W9uYEdYUVa79Axb7Rh"
        ));
        assert!(!is_spotify_track_uri(
            "https://example.com/track/4iV5W9uYEdYUVa79Axb7Rh"
        ));
    }

    #[test]
    fn guest_and_ride_names_are_validated_separately() {
        assert!(valid_display_name("Night Owl"));
        assert!(!valid_display_name(&"x".repeat(41)));
        assert!(valid_ride_name(&"R".repeat(80)));
        assert!(!valid_ride_name("   "));
    }

    #[test]
    fn cors_defaults_can_be_limited_to_local_web_origins() {
        let local = "http://localhost:3000,http://127.0.0.1:3000";
        assert!(is_origin_allowed(local, Some("http://localhost:3000")));
        assert!(is_origin_allowed(local, Some("http://127.0.0.1:3000")));
        assert!(!is_origin_allowed(local, Some("http://localhost:3001")));
        assert!(!is_origin_allowed(local, Some("https://untrusted.example")));
    }

    #[test]
    fn websocket_session_token_uses_a_header_not_the_url() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            header::HeaderValue::from_static("ridevoice.v1, ridevoice-auth.signed.token"),
        );
        assert_eq!(session_token_from_headers(&headers), Some("signed.token"));
        headers.insert(
            AUTHORIZATION,
            header::HeaderValue::from_static("Bearer bearer.token"),
        );
        assert_eq!(session_token_from_headers(&headers), Some("bearer.token"));
    }
}
