package app.ridevoice

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.View
import android.widget.*

class MainActivity : Activity() {
    private val handler = Handler(Looper.getMainLooper())
    private lateinit var state: TextView
    private lateinit var mute: Button
    private var pendingAction: String? = null
    private val permissions = arrayOf(Manifest.permission.RECORD_AUDIO,
        Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT,
        Manifest.permission.BLUETOOTH_ADVERTISE)
    private val refresh = object : Runnable {
        override fun run() {
            state.text = RideService.status
            mute.text = if (RideService.muted) "Unmute microphone" else "Mute microphone"
            handler.postDelayed(this, 500)
        }
    }
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val layout = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(36, 64, 36, 32)
            setBackgroundColor(Color.rgb(17, 20, 22))
        }
        fun label(text: String, size: Float) = TextView(this).apply {
            this.text = text; textSize = size; setTextColor(Color.WHITE)
            setPadding(0, 8, 0, 12); layout.addView(this)
        }
        fun button(text: String, action: () -> Unit): Button = Button(this).apply {
            this.text = text; setOnClickListener { action() }; layout.addView(this)
        }
        label("RIDE VOICE", 14f)
        label("Offline intercom", 30f)
        label("One phone hosts. Keep both phones close and pair while the screens are on.", 16f)
        state = label(RideService.status, 17f)
        button("Host ride") { begin("host") }
        button("Join nearest ride") { begin("join") }
        mute = button("Mute microphone") { send("mute") }
        button("End ride") {
            stopService(Intent(this, RideService::class.java))
            RideService.status = "Ready"
        }
        setContentView(layout)
    }
    private fun begin(action: String) {
        if (permissions.any { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }) {
            pendingAction = action
            requestPermissions(permissions, 1)
        } else send(action)
    }
    private fun send(action: String) {
        if (action == "mute" && !RideService.running) return
        val intent = Intent(this, RideService::class.java).setAction(action)
        if (action == "mute") startService(intent) else startForegroundService(intent)
    }
    override fun onRequestPermissionsResult(requestCode: Int, p: Array<String>, grants: IntArray) {
        super.onRequestPermissionsResult(requestCode, p, grants)
        if (requestCode == 1 && grants.isNotEmpty() && grants.all { it == PackageManager.PERMISSION_GRANTED })
            pendingAction?.let { send(it) }
        else state.text = "Microphone and nearby-device permissions are required."
        pendingAction = null
    }
    override fun onResume() { super.onResume(); handler.post(refresh) }
    override fun onPause() { handler.removeCallbacks(refresh); super.onPause() }
}
