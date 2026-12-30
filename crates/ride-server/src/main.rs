mod auth;

use std::env;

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
struct RegisterRequest {
    email: String,
    password: String,
    display_name: String,
}

#[derive(Debug, Deserialize)]
struct LoginRequest {
    email: String,
    password: String,
}

#[derive(Debug, Serialize)]
struct AuthResponse {
    access_token: String,
    token_type: &'static str,
    expires_in: u64,
    user_id: Uuid,
    display_name: String,
}

#[derive(Debug, Deserialize)]
struct CreateRide {
    name: String,
    max_participants: u8,
    max_separation_meters: u32,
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

async fn cors(request: Request<Body>, next: Next) -> Response<Body> {
    let mut response = if request.method() == Method::OPTIONS {
        Response::builder()
            .status(StatusCode::NO_CONTENT)
            .body(Body::empty())
            .unwrap_or_else(|_| Response::new(Body::empty()))
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        header::HeaderValue::from_static("*"),
    );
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

fn map_domain_error(err: ride_domain::RideError) -> (StatusCode, Json<ErrorBody>) {
    let status = match err {
        ride_domain::RideError::RideFull => StatusCode::CONFLICT,
        ride_domain::RideError::ParticipantNotFound => StatusCode::NOT_FOUND,
        _ => StatusCode::BAD_REQUEST,
    };
    error(status, err.to_string())
}

fn claims_from_headers(
    headers: &HeaderMap,
    state: &AppState,
) -> Result<Claims, (StatusCode, Json<ErrorBody>)> {
    let value = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "bearer token required"))?;
    state
        .auth
        .verify(value)
        .map_err(|_| error(StatusCode::UNAUTHORIZED, "invalid or expired token"))
}

fn valid_email(email: &str) -> bool {
    let email = email.trim();
    email.len() <= 254 && email.contains('@') && !email.chars().any(char::is_whitespace)
}

async fn register(
    State(state): State<AppState>,
    Json(request): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<AuthResponse>), (StatusCode, Json<ErrorBody>)> {
    if !valid_email(&request.email)
        || request.password.len() < 12
        || request.password.len() > 256
        || request.display_name.trim().is_empty()
        || request.display_name.chars().count() > 80
    {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "valid email, 12–256 character password, and display name required",
        ));
    }
    let password = request.password;
    let password_hash = tokio::task::spawn_blocking(move || auth::hash_password(password))
        .await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "password hashing failed"))?
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "password hashing failed"))?;
    let row = sqlx::query_as::<_, (Uuid, String)>(
        "INSERT INTO users (email, password_hash, display_name) VALUES ($1, $2, $3) RETURNING id, display_name",
    )
        .bind(request.email.trim().to_lowercase())
        .bind(password_hash)
        .bind(request.display_name.trim())
        .fetch_one(&state.pool).await
        .map_err(|err| if err.as_database_error().is_some_and(|db| db.is_unique_violation()) {
            error(StatusCode::CONFLICT, "email is already registered")
        } else { error(StatusCode::INTERNAL_SERVER_ERROR, "could not create account") })?;
    let now = auth::unix_time_seconds()
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "system clock error"))?;
    let token = state
        .auth
        .issue(row.0, now)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "could not issue token"))?;
    Ok((
        StatusCode::CREATED,
        Json(AuthResponse {
            access_token: token,
            token_type: "Bearer",
            expires_in: 86_400,
            user_id: row.0,
            display_name: row.1,
        }),
    ))
}

async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> Result<Json<AuthResponse>, (StatusCode, Json<ErrorBody>)> {
    if !valid_email(&request.email) || request.password.is_empty() || request.password.len() > 256 {
        return Err(error(StatusCode::UNAUTHORIZED, "invalid email or password"));
    }
    let row = sqlx::query_as::<_, (Uuid, String, String)>(
        "SELECT id, password_hash, display_name FROM users WHERE email = $1",
    )
    .bind(request.email.trim().to_lowercase())
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "login unavailable"))?
    .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid email or password"))?;
    let password = request.password;
    let hash = row.1;
    let verified = tokio::task::spawn_blocking(move || auth::verify_password(password, hash))
        .await
        .map_err(|_| {
            error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "password verification failed",
            )
        })?;
    if !verified {
        return Err(error(StatusCode::UNAUTHORIZED, "invalid email or password"));
    }
    let now = auth::unix_time_seconds()
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "system clock error"))?;
    let token = state
        .auth
        .issue(row.0, now)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "could not issue token"))?;
    Ok(Json(AuthResponse {
        access_token: token,
        token_type: "Bearer",
        expires_in: 86_400,
        user_id: row.0,
        display_name: row.2,
    }))
}

async fn create_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<CreateRide>,
) -> Result<(StatusCode, Json<Ride>), (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state)?;
    let config = RideConfig {
        max_participants: request.max_participants,
        max_separation_meters: request.max_separation_meters,
    };
    if !(2..=50).contains(&config.max_participants)
        || !(100..=20_000).contains(&config.max_separation_meters)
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
    sqlx::query("INSERT INTO rides (id, host_id, name, status, max_participants, max_separation_meters) VALUES ($1, $2, $3, 'active', $4, $5)")
        .bind(ride_id).bind(claims.sub).bind(request.name.trim())
        .bind(i16::from(config.max_participants)).bind(config.max_separation_meters as i32)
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
    let row = sqlx::query_as::<_, (Uuid, String, i16, i32, i64, DateTime<Utc>, Uuid, bool, bool)>(
        "SELECT id, name, max_participants, max_separation_meters, (SELECT count(*) FROM ride_participants p WHERE p.ride_id = rides.id AND p.left_at IS NULL), created_at, host_id, music_enabled, music_allow_all FROM rides WHERE id = $1 AND status = 'active'",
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
        name: row.1,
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
    let claims = claims_from_headers(&headers, &state)?;
    let member: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ride_participants WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL)")
        .bind(ride_id).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    if !member {
        return Err(error(
            StatusCode::FORBIDDEN,
            "active ride membership required",
        ));
    }
    Ok(Json(load_ride(&state.pool, ride_id).await?))
}

async fn join_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<Json<Ride>, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state)?;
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
        .bind(ride_id).bind(claims.sub).fetch_one(&mut *tx).await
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
        sqlx::query("INSERT INTO ride_participants (ride_id, user_id, role) VALUES ($1, $2, 'rider') ON CONFLICT (ride_id, user_id) DO UPDATE SET left_at = NULL, joined_at = now(), last_seen_at = now()")
            .bind(ride_id).bind(claims.sub).execute(&mut *tx).await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "join failed"))?;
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
            user_id: claims.sub,
        });
    }
    Ok(Json(load_ride(&state.pool, ride_id).await?))
}

async fn leave_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state)?;
    let role: Option<String> = sqlx::query_scalar("SELECT role FROM ride_participants WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL")
        .bind(ride_id).bind(claims.sub).fetch_optional(&state.pool).await
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    let role = role.ok_or_else(|| error(StatusCode::NOT_FOUND, "active participant not found"))?;
    if role == "host" {
        return Err(error(StatusCode::FORBIDDEN, "host must end the ride"));
    }
    sqlx::query("UPDATE ride_participants SET left_at = now(), location_sharing = false WHERE ride_id = $1 AND user_id = $2 AND left_at IS NULL")
        .bind(ride_id).bind(claims.sub).execute(&state.pool).await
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
    let claims = claims_from_headers(&headers, &state)?;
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

async fn end_ride(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state)?;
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
    let claims = claims_from_headers(&headers, &state)?;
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
    let claims = claims_from_headers(&headers, &state)?;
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
    let claims = claims_from_headers(&headers, &state)?;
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

async fn add_queue_entry(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(ride_id): Path<Uuid>,
    Json(request): Json<QueueAddRequest>,
) -> Result<(StatusCode, Json<Uuid>), (StatusCode, Json<ErrorBody>)> {
    let claims = claims_from_headers(&headers, &state)?;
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
    let id: Uuid = sqlx::query_scalar("INSERT INTO ride_music_queue (ride_id,provider,provider_track_id,title,artist,album,artwork_url,requested_by,position) SELECT $1,$2,$3,$4,$5,$6,$7,$8,COALESCE((SELECT max(position)+1 FROM ride_music_queue WHERE ride_id=$1),1) RETURNING id")
        .bind(ride_id).bind(request.provider).bind(track.provider_id).bind(track.title).bind(track.artist)
        .bind(track.album).bind(track.artwork_url).bind(claims.sub).fetch_one(&state.pool).await
        .map_err(|err| if err.as_database_error().is_some_and(|db| db.is_unique_violation()) {
            error(StatusCode::CONFLICT, "track is already queued")
        } else { error(StatusCode::INTERNAL_SERVER_ERROR, "queue update failed") })?;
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
    let claims = claims_from_headers(&headers, &state)?;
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
    let claims = claims_from_headers(&headers, &state)?;
    if !music_controller(&state.pool, ride_id, claims.sub).await? {
        return Err(error(
            StatusCode::FORBIDDEN,
            "music control is disabled or not permitted",
        ));
    }
    let result =
        sqlx::query("DELETE FROM ride_music_queue WHERE id=$1 AND ride_id=$2 AND requested_by=$3")
            .bind(entry_id)
            .bind(ride_id)
            .bind(claims.sub)
            .execute(&state.pool)
            .await
            .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "queue removal failed"))?;
    if result.rows_affected() == 0 {
        return Err(error(
            StatusCode::NOT_FOUND,
            "your queue entry was not found",
        ));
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
    let claims = claims_from_headers(&headers, &state)?;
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
    let claims = claims_from_headers(&headers, &state)?;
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
    let claims = claims_from_headers(&headers, &state)?;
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
    let claims = claims_from_headers(&headers, &state)?;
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
    let claims = claims_from_headers(&headers, &state)?;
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
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/rides", post(create_ride))
        .route("/api/rides/{ride_id}", get(get_ride))
        .route("/api/rides/{ride_id}/participants", post(join_ride))
        .route("/api/rides/{ride_id}/leave", post(leave_ride))
        .route(
            "/api/rides/{ride_id}/participants/{participant_id}",
            axum::routing::delete(remove_participant),
        )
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
