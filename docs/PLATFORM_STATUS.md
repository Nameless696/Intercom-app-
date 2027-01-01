# Platform status

| Platform | Present in repository | Current scope | Group ride status |
|---|---|---|---|
| Web | HTML, CSS, JavaScript; Node static/signaling server | Guest group UI, invitation links, QR scanning where browser support exists, and separate browser voice prototype | Guest API integration requires PostgreSQL and the Rust API; QR image generation and map tiles are not included |
| Android | Kotlin BLE prototype | Offline two-phone voice, experimental | No group API, maps, or collaborative music client |
| iOS | Swift BLE prototype | Offline two-phone voice, experimental | No group API, maps, or collaborative music client |

The web client stays in vanilla JavaScript during this step to avoid removing the working voice flow and to deliver the guest/API contract first. Dioxus remains an option for a later feature-parity migration; rewriting screens before the API is stable would add risk without improving native BLE behavior. Mobile group sessions, background location, QR scanning, native voice control, and host music adapters still need dedicated implementation and device verification.
