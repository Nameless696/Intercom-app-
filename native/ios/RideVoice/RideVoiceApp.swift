import SwiftUI

@main
struct RideVoiceApp: App {
    @StateObject private var ride = RideManager()
    var body: some Scene {
        WindowGroup {
            VStack(alignment: .leading, spacing: 18) {
                Text("RIDE VOICE").font(.caption.bold()).tracking(3).foregroundColor(.orange)
                Text("Offline intercom").font(.largeTitle.bold())
                Text("One phone hosts. Pair while both screens are on.")
                    .foregroundColor(.secondary)
                Text(ride.status).font(.headline)
                Button("Host ride") { ride.begin(host: true) }
                Button("Join nearest ride") { ride.begin(host: false) }
                Button(ride.muted ? "Unmute microphone" : "Mute microphone") { ride.muted.toggle() }
                Button("End ride", role: .destructive) { ride.end() }
                Spacer()
            }
            .buttonStyle(.borderedProminent)
            .tint(.orange)
            .padding(28)
        }
    }
}
