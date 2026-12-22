# Ride Voice

A browser prototype for rider-to-passenger voice chat. Each person uses a phone. The rider can pair a Bluetooth helmet headset directly with their phone. The passenger can use a headset with a microphone or the phone's audio.

## Run locally

Install Node.js 20 or later, then run `npm start` in this folder. Open http://localhost:3000 on the computer. Allow microphone access and create a ride. A second browser tab can join using the six-character code. Use headphones to avoid feedback.

## Test with phones

Both phones must open the same server URL. Mobile browsers require a trusted HTTPS origin for microphone access. Plain HTTP on a computer's LAN address will not work for microphone access. Deploy the Node application to an HTTPS hosting service to try it on phones. The prototype's voice connection uses local network candidates only, so keep both phones on the same local Wi-Fi network. Some networks may prevent direct device-to-device audio.

Pair the helmet with the rider's phone before opening the page. Create a ride on one phone and join with the code on the other. Check two-way audio, mute and leave while stationary. Browser audio routing depends on the phone and headset. This prototype does not guarantee Bluetooth microphone selection or background operation with the screen locked.

## Scope

This first version uses a shared server for connection setup and WebRTC for voice. It is a foreground browser experiment, not a native offline mobile app. It does not implement automatic reconnection, a native audio device picker, or KTM dashboard integration. A production mobile version would need dedicated testing on Android and iPhone, including mixed pairs, Bluetooth call audio and locked-screen operation.

## Shared phone testing on Render

This folder includes a `render.yaml` deployment definition. Render provides a public HTTPS address for a web service.

1. Put these project files in a Git repository you control.
2. In Render, create a Blueprint from that repository, or create a Web Service using the Node runtime.
3. For a Web Service, set the build command to `npm install` and the start command to `npm start`. Choose the free plan if available.
4. After deployment, open the service's HTTPS address on both phones connected to the same Wi-Fi.
5. Create a ride, enable the microphone, and wait for the room connection. On the second phone, enter the code and allow microphone access.

The service is public once deployed. Use it for short tests and avoid sensitive conversations. Voice is intended to travel directly between devices on the local network. Network restrictions may prevent this. Free hosting can take time to wake up after inactivity.

Render documentation: https://render.com/docs/web-services
