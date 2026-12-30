# Native offline prototype

This is an experimental native replacement for the browser audio path. It uses Bluetooth Low Energy (BLE) between phones, with no internet, Wi-Fi or server required during a ride. A helmet headset connects to its owner's phone as a separate Bluetooth audio device.

## Current behavior

- One phone hosts and the other joins the first matching nearby host. Pair with both screens on, away from other hosts.
- Voice uses 20 ms, 8 kHz mono IMA ADPCM frames over a custom BLE GATT characteristic. Both platforms use the same frame format.
- Android uses a microphone foreground service and a wake lock during audio. iOS declares audio and Bluetooth background modes and uses a voice-chat audio session.
- The joining phone attempts to reconnect after a link loss. Automatic recovery depends on the host being discoverable and the operating system allowing background activity.
- Prefer the Android phone as host for mixed-device tests. iOS changes advertising behavior in the background, which can prevent Android from rediscovering an iPhone host.

This is a development prototype. BLE advertising support, negotiated packet size, sustained throughput, audio routing and background behavior vary by device. It requires a BLE payload of at least 86 bytes. There is no verified guarantee of screen-off operation, long-ride stability or headset compatibility yet. Pairing selects a nearby host without a confirmation step. Use only in controlled tests and avoid sensitive conversations.

## Android build

Open `native/android` in Android Studio. Install Android SDK 35 and use JDK 17 with Gradle 8.9. If the IDE requests a Gradle wrapper, generate one from that directory with an installed Gradle using `gradle wrapper --gradle-version 8.9`. Then build and install the app on an Android 12 or newer phone. Grant microphone and nearby-device permissions.

## iPhone build

On a Mac, install Xcode and XcodeGen. From `native/ios`, run `xcodegen generate`, then open `RideVoice.xcodeproj`. Select your development team and a unique bundle identifier in signing settings, then run on a physical iPhone with iOS 16 or newer. Allow microphone and Bluetooth access. Apple signing and device installation are required.

## Test sequence

1. Install both native apps. Turn on Bluetooth and leave both screens on.
2. On Android tap **Host ride**. On iPhone tap **Join nearest ride**.
3. Wait for **Connected · offline voice** and speak both ways. Test mute.
4. Lock one screen, then both screens. Check that voice continues for several minutes.
5. Move out of range and back. Check whether the joiner reconnects and whether voice resumes. End and pair again if it does not.
6. Repeat with the helmet headset paired to its owner's phone. Check both microphone and output routing while stationary.
7. Repeat with Wi-Fi and mobile data off. Keep Bluetooth on.

Record the phone models, OS versions, duration, dropouts and any failures. Stop testing before riding if audio or reconnection is unreliable.
