# Platform status

| Platform | Present in repository | Current scope | Group ride status |
|---|---|---|---|
| Web | HTML, CSS, JavaScript; Node static/signaling server | Guest group UI, invitation links, QR scanning where browser support exists, separate browser voice prototype, local audio, and Spotify Premium playback controls | Spotify needs a configured Client ID and host authorization; it controls only the host's active device. Remote controls need the RideVoice page active. Local audio is foreground-browser only. QR image generation and map tiles are not included |
| Android | Kotlin BLE prototype | Offline two-phone voice, experimental | No group API, maps, or collaborative music client |
| iOS | Swift BLE prototype | Offline two-phone voice, experimental | No group API, maps, or collaborative music client |

The web client stays in vanilla JavaScript to preserve the working voice flow. Dioxus remains an option for a later feature-parity migration. Mobile group sessions, background location, native voice control, and native music adapters still need dedicated implementation and device verification. Local browser audio may be blocked by autoplay policy or suspended when the host's screen locks. Spotify playback depends on Spotify Premium, an authorized host account, a supported active Spotify device, and Spotify's current developer policies.
