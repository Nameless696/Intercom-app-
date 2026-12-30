package app.ridevoice

import android.annotation.SuppressLint
import android.app.*
import android.bluetooth.*
import android.bluetooth.le.*
import android.content.Intent
import android.media.*
import android.os.*
import java.util.UUID
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

@SuppressLint("MissingPermission")
class RideService : Service() {
    companion object {
        @Volatile var status = "Ready"
        @Volatile var running = false
        @Volatile var muted = false
        val SERVICE: UUID = UUID.fromString("b8d83e40-5db9-4f2d-9906-24ea219c32a1")
        val AUDIO: UUID = UUID.fromString("b8d83e41-5db9-4f2d-9906-24ea219c32a1")
        val CCC: UUID = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb")
    }
    private val manager get() = getSystemService(BLUETOOTH_SERVICE) as BluetoothManager
    private val audio get() = getSystemService(AUDIO_SERVICE) as AudioManager
    private var server: BluetoothGattServer? = null
    private var client: BluetoothGatt? = null
    private var characteristic: BluetoothGattCharacteristic? = null
    private var remote: BluetoothDevice? = null
    private var host = false
    private var scanning = false
    private var connected = false
    private var mtu = 23
    private val sending = AtomicBoolean(false)
    private val capturing = AtomicBoolean(false)
    private val incoming = ArrayBlockingQueue<ShortArray>(8)
    private val handler = Handler(Looper.getMainLooper())
    private var recorder: AudioRecord? = null
    private var player: AudioTrack? = null
    private var previousMode = AudioManager.MODE_NORMAL
    private var audioConfigured = false
    private var wakeLock: PowerManager.WakeLock? = null
    override fun onBind(intent: Intent?): IBinder? = null
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action
        if (action == "mute") { muted = !muted; return START_NOT_STICKY }
        if (running) return START_NOT_STICKY
        if (action != "host" && action != "join") { stopSelf(); return START_NOT_STICKY }
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(NotificationChannel("ride", "Ride voice", NotificationManager.IMPORTANCE_LOW))
        val notification = Notification.Builder(this, "ride")
            .setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setContentTitle("Ride Voice active").setContentText("Open the app to end the ride")
            .setContentIntent(PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT))
            .setOngoing(true).build()
        startForeground(42, notification)
        running = true; muted = false; host = action == "host"
        try {
            if (manager.adapter?.isEnabled != true) { fail("Turn on Bluetooth first."); return START_NOT_STICKY }
            if (host) startHost() else startScan()
        } catch (e: Exception) { fail("Bluetooth could not start: ${e.message}") }
        return START_NOT_STICKY
    }
    private fun fail(message: String) {
        status = message
        stopSelf()
    }
    private fun startHost() {
        val service = BluetoothGattService(SERVICE, BluetoothGattService.SERVICE_TYPE_PRIMARY)
        val ch = BluetoothGattCharacteristic(AUDIO, BluetoothGattCharacteristic.PROPERTY_NOTIFY or
            BluetoothGattCharacteristic.PROPERTY_WRITE or BluetoothGattCharacteristic.PROPERTY_WRITE_NO_RESPONSE,
            BluetoothGattCharacteristic.PERMISSION_WRITE)
        ch.addDescriptor(BluetoothGattDescriptor(CCC,
            BluetoothGattDescriptor.PERMISSION_READ or BluetoothGattDescriptor.PERMISSION_WRITE))
        characteristic = ch
        service.addCharacteristic(ch)
        server = manager.openGattServer(this, serverCallback) ?: error("GATT server unavailable")
        if (server?.addService(service) != true) error("Could not add voice service")
        status = "Starting host…"
    }
    private val advertiseCallback = object : AdvertiseCallback() {
        override fun onStartSuccess(settingsInEffect: AdvertiseSettings) { status = "Hosting · waiting for a phone" }
        override fun onStartFailure(errorCode: Int) { handler.post { fail("Advertising failed ($errorCode)") } }
    }
    private val serverCallback = object : BluetoothGattServerCallback() {
        override fun onServiceAdded(code: Int, service: BluetoothGattService) {
            if (code != BluetoothGatt.GATT_SUCCESS) { handler.post { fail("Voice service unavailable ($code)") }; return }
            val settings = AdvertiseSettings.Builder().setAdvertiseMode(AdvertiseSettings.ADVERTISE_MODE_LOW_LATENCY)
                .setConnectable(true).setTxPowerLevel(AdvertiseSettings.ADVERTISE_TX_POWER_HIGH).build()
            val data = AdvertiseData.Builder().addServiceUuid(ParcelUuid(SERVICE)).build()
            try { manager.adapter.bluetoothLeAdvertiser?.startAdvertising(settings, data, advertiseCallback)
                ?: handler.post { fail("BLE advertising unsupported") } }
            catch (e: Exception) { handler.post { fail("Advertising failed: ${e.message}") } }
        }
        override fun onMtuChanged(device: BluetoothDevice, newMtu: Int) { mtu = newMtu }
        override fun onConnectionStateChange(device: BluetoothDevice, code: Int, newState: Int) {
            if (newState == BluetoothProfile.STATE_CONNECTED) {
                if (remote != null && remote != device) { server?.cancelConnection(device); return }
                remote = device; mtu = 23; status = "Phone connected · setting up audio"
            } else if (newState == BluetoothProfile.STATE_DISCONNECTED && remote == device) {
                remote = null; connected = false; stopAudio(); sending.set(false)
                status = "Disconnected · waiting for a phone"
            }
        }
        override fun onDescriptorWriteRequest(device: BluetoothDevice, requestId: Int,
            descriptor: BluetoothGattDescriptor, preparedWrite: Boolean, responseNeeded: Boolean,
            offset: Int, value: ByteArray) {
            if (responseNeeded) server?.sendResponse(device, requestId, BluetoothGatt.GATT_SUCCESS, 0, null)
            if (descriptor.uuid == CCC && device == remote) {
                if (value.contentEquals(BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE)) {
                    if (mtu < VoiceCodec.PACKET + 3) {
                        status = "Bluetooth packet size too small"
                        server?.cancelConnection(device)
                        return
                    }
                    connected = true; status = "Connected · offline voice"; startAudio()
                } else { connected = false; stopAudio(); status = "Audio paused" }
            }
        }
        override fun onCharacteristicWriteRequest(device: BluetoothDevice, requestId: Int,
            ch: BluetoothGattCharacteristic, preparedWrite: Boolean, responseNeeded: Boolean,
            offset: Int, value: ByteArray) {
            if (device == remote && ch.uuid == AUDIO) receive(value)
            if (responseNeeded) server?.sendResponse(device, requestId, BluetoothGatt.GATT_SUCCESS, 0, null)
        }
        override fun onNotificationSent(device: BluetoothDevice, code: Int) { sending.set(false) }
    }
    private fun startScan() {
        status = "Looking for a host…"
        val scanner = manager.adapter.bluetoothLeScanner ?: error("BLE scanner unavailable")
        val filter = ScanFilter.Builder().setServiceUuid(ParcelUuid(SERVICE)).build()
        scanner.startScan(listOf(filter), ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build(), scanCallback)
        scanning = true
    }
    private val scanCallback = object : ScanCallback() {
        override fun onScanResult(callbackType: Int, result: ScanResult) {
            if (!scanning || !running) return
            scanning = false
            manager.adapter.bluetoothLeScanner?.stopScan(this)
            status = "Connecting…"
            client = result.device.connectGatt(this@RideService, false, clientCallback, BluetoothDevice.TRANSPORT_LE)
        }
        override fun onScanFailed(errorCode: Int) { handler.post { fail("Scan failed ($errorCode)") } }
    }
    private val clientCallback = object : BluetoothGattCallback() {
        override fun onConnectionStateChange(gatt: BluetoothGatt, code: Int, newState: Int) {
            if (newState == BluetoothProfile.STATE_CONNECTED) gatt.requestMtu(247)
            if (newState == BluetoothProfile.STATE_DISCONNECTED) {
                connected = false; stopAudio(); sending.set(false); gatt.close(); client = null
                status = "Disconnected · reconnecting…"
                if (running) handler.postDelayed({ if (running && !host && client == null && !scanning) {
                    try { startScan() } catch (e: Exception) { fail("Reconnect failed") }
                } }, 1500)
            }
        }
        override fun onMtuChanged(gatt: BluetoothGatt, newMtu: Int, code: Int) {
            mtu = newMtu
            if (newMtu < VoiceCodec.PACKET + 3) { handler.post { fail("Bluetooth MTU too small for voice") }; return }
            gatt.discoverServices()
        }
        override fun onServicesDiscovered(gatt: BluetoothGatt, code: Int) {
            val ch = gatt.getService(SERVICE)?.getCharacteristic(AUDIO)
            if (ch == null) { handler.post { fail("Voice service not found") }; return }
            characteristic = ch
            gatt.setCharacteristicNotification(ch, true)
            val descriptor = ch.getDescriptor(CCC) ?: return
            descriptor.value = BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE
            gatt.writeDescriptor(descriptor)
        }
        override fun onDescriptorWrite(gatt: BluetoothGatt, descriptor: BluetoothGattDescriptor, code: Int) {
            if (code == BluetoothGatt.GATT_SUCCESS) {
                connected = true; status = "Connected · offline voice"; startAudio()
            } else handler.post { fail("Could not subscribe to voice") }
        }
        @Deprecated("Legacy callback")
        override fun onCharacteristicChanged(gatt: BluetoothGatt, ch: BluetoothGattCharacteristic) {
            receive(ch.value ?: return)
        }
        override fun onCharacteristicWrite(gatt: BluetoothGatt, ch: BluetoothGattCharacteristic, code: Int) {
            sending.set(false)
        }
    }
    @Synchronized private fun transmit(packet: ByteArray) {
        if (!connected || !sending.compareAndSet(false, true)) return
        val ch = characteristic
        try {
            val ok = if (host) {
                val device = remote
                if (ch == null || device == null || mtu < VoiceCodec.PACKET + 3) false
                else { ch.value = packet; server?.notifyCharacteristicChanged(device, ch, false) == true }
            } else {
                if (ch == null) false else {
                    ch.writeType = BluetoothGattCharacteristic.WRITE_TYPE_NO_RESPONSE
                    ch.value = packet
                    client?.writeCharacteristic(ch) == true
                }
            }
            if (!ok) sending.set(false)
        } catch (_: Exception) { sending.set(false) }
    }
    private fun receive(packet: ByteArray) {
        val pcm = VoiceCodec.decode(packet) ?: return
        if (!incoming.offer(pcm)) { incoming.poll(); incoming.offer(pcm) }
    }
    @Synchronized private fun startAudio() {
        if (!capturing.compareAndSet(false, true)) return
        try {
            previousMode = audio.mode
            wakeLock = (getSystemService(POWER_SERVICE) as PowerManager)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "RideVoice:voice")
            wakeLock?.acquire()
            audio.mode = AudioManager.MODE_IN_COMMUNICATION
            audioConfigured = true
            audio.availableCommunicationDevices.firstOrNull {
                it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO || it.type == AudioDeviceInfo.TYPE_BLE_HEADSET
            }?.let { audio.setCommunicationDevice(it) }
            val minIn = AudioRecord.getMinBufferSize(8000, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            val minOut = AudioTrack.getMinBufferSize(8000, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT)
            recorder = AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, 8000,
                AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(minIn, 1280))
            player = AudioTrack(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build(),
                AudioFormat.Builder().setSampleRate(8000).setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                    .setEncoding(AudioFormat.ENCODING_PCM_16BIT).build(), maxOf(minOut, 1280), AudioTrack.MODE_STREAM,
                AudioManager.AUDIO_SESSION_ID_GENERATE)
            val input = recorder!!; val output = player!!
            input.startRecording(); output.play()
            thread(name = "ride-capture") {
                val pcm = ShortArray(VoiceCodec.SAMPLES)
                var sequence = 0
                while (capturing.get() && recorder === input) {
                    var n = 0
                    while (n < pcm.size && capturing.get()) {
                        val count = input.read(pcm, n, pcm.size - n)
                        if (count <= 0) break
                        n += count
                    }
                    if (n == pcm.size) {
                        if (muted) pcm.fill(0)
                        transmit(VoiceCodec.encode(pcm, sequence++ and 65535))
                    } else if (n == 0) break
                }
            }
            thread(name = "ride-playback") {
                while (capturing.get() && player === output) {
                    val frame = incoming.poll(100, java.util.concurrent.TimeUnit.MILLISECONDS) ?: continue
                    output.write(frame, 0, frame.size)
                }
            }
        } catch (e: Exception) {
            status = "Audio failed: ${e.message}"; stopAudio()
        }
    }
    @Synchronized private fun stopAudio() {
        capturing.set(false)
        try { recorder?.stop() } catch (_: Exception) {}
        try { player?.stop() } catch (_: Exception) {}
        recorder?.release(); recorder = null
        player?.release(); player = null
        incoming.clear()
        wakeLock?.let { if (it.isHeld) it.release() }
        wakeLock = null
        if (audioConfigured) {
            audio.clearCommunicationDevice(); audio.mode = previousMode; audioConfigured = false
        }
    }
    override fun onDestroy() {
        running = false; connected = false
        handler.removeCallbacksAndMessages(null)
        stopAudio()
        try { if (scanning) manager.adapter.bluetoothLeScanner?.stopScan(scanCallback) } catch (_: Exception) {}
        try { if (host) manager.adapter.bluetoothLeAdvertiser?.stopAdvertising(advertiseCallback) } catch (_: Exception) {}
        client?.disconnect(); client?.close(); client = null
        server?.close(); server = null; remote = null
        scanning = false; sending.set(false); muted = false
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }
}
