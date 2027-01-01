# Platform status

| Platform | Present in repository | Current scope | Group ride status |
|---|---|---|---|
| Web | HTML, CSS, JavaScript; Node static/signaling server | Guest group UI, invitation links, QR scanning where browser support exists, separate browser voice prototype, and host-local audio queue | Guest API integration requires PostgreSQL and the Rust API; local audio is foreground-browser only, while QR image generation and map tiles are not included |
| Android | Kotlin BLE prototype | Offline two-phone voice, experimental | No group API, maps, or collaborative music client |
| iOS | Swift BLE prototype | Offline two-phone voice, experimental | No group API, maps, or collaborative music client |

The web client stays in vanilla JavaScript to preserve the working voice flow. Dioxus remains an option for a later feature-parity migration. Mobile group sessions, background location, native voice control, and native music adapters still need dedicated implementation and device verification. Local browser audio may be blocked by autoplay policy or suspended when the host's screen locks; no third-party music service is controlled.
