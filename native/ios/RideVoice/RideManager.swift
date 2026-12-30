import Foundation
import CoreBluetooth
import AVFoundation
import Combine

final class RideManager: NSObject, ObservableObject, CBCentralManagerDelegate,
    CBPeripheralDelegate, CBPeripheralManagerDelegate {
    static let service = CBUUID(string: "b8d83e40-5db9-4f2d-9906-24ea219c32a1")
    static let audioID = CBUUID(string: "b8d83e41-5db9-4f2d-9906-24ea219c32a1")
    @Published var status = "Ready"
    @Published var muted = false
    private var central: CBCentralManager?
    private var peripheral: CBPeripheralManager?
    private var remote: CBPeripheral?
    private var subscriber: CBCentral?
    private var characteristic: CBCharacteristic?
    private var hosting = false
    private var active = false
    private var blocked = false
    private var pending: [Data] = []
    private let voice = VoiceAudio()
    private var sessionID = UUID()

    override init() {
        super.init()
        voice.onPacket = { [weak self] packet in
            DispatchQueue.main.async { self?.enqueue(packet) }
        }
    }
    func begin(host: Bool) {
        guard central == nil && peripheral == nil else { status = "End the current ride first"; return }
        let id = UUID(); sessionID = id
        status = "Requesting microphone…"
        AVAudioSession.sharedInstance().requestRecordPermission { [weak self] allowed in
            DispatchQueue.main.async {
                guard let self = self, self.sessionID == id else { return }
                guard allowed else { self.status = "Allow microphone access in Settings"; return }
                self.hosting = host
                self.status = "Starting Bluetooth…"
                if host { self.peripheral = CBPeripheralManager(delegate: self, queue: .main) }
                else { self.central = CBCentralManager(delegate: self, queue: .main) }
            }
        }
    }
    func peripheralManagerDidUpdateState(_ peripheral: CBPeripheralManager) {
        guard peripheral === self.peripheral else { return }
        guard peripheral.state == .poweredOn else {
            status = "Bluetooth unavailable (\(peripheral.state.rawValue))"; return
        }
        let ch = CBMutableCharacteristic(type: Self.audioID,
            properties: [.notify, .write, .writeWithoutResponse], value: nil,
            permissions: [.writeable])
        characteristic = ch
        let service = CBMutableService(type: Self.service, primary: true)
        service.characteristics = [ch]
        peripheral.add(service)
    }
    func peripheralManager(_ peripheral: CBPeripheralManager, didAdd service: CBService, error: Error?) {
        if let error = error { status = error.localizedDescription; return }
        peripheral.startAdvertising([CBAdvertisementDataServiceUUIDsKey: [Self.service]])
    }
    func peripheralManagerDidStartAdvertising(_ peripheral: CBPeripheralManager, error: Error?) {
        status = error?.localizedDescription ?? "Hosting · waiting for a phone"
    }
    func peripheralManager(_ peripheral: CBPeripheralManager, central: CBCentral,
                           didSubscribeTo characteristic: CBCharacteristic) {
        guard characteristic.uuid == Self.audioID else { return }
        if subscriber != nil && subscriber?.identifier != central.identifier { return }
        guard central.maximumUpdateValueLength >= VoiceCodec.packetSize else {
            status = "Bluetooth packet size too small"; return
        }
        subscriber = central
        startVoice()
    }
    func peripheralManager(_ peripheral: CBPeripheralManager, central: CBCentral,
                           didUnsubscribeFrom characteristic: CBCharacteristic) {
        if subscriber?.identifier == central.identifier {
            subscriber = nil; stopVoice(); status = "Disconnected · hosting"
        }
    }
    func peripheralManager(_ peripheral: CBPeripheralManager, didReceiveWrite requests: [CBATTRequest]) {
        for request in requests {
            if request.central.identifier == subscriber?.identifier, let data = request.value {
                voice.play(data)
            }
            if request.characteristic.properties.contains(.write) {
                peripheral.respond(to: request, withResult: .success)
            }
        }
    }
    func peripheralManagerIsReady(toUpdateSubscribers peripheral: CBPeripheralManager) {
        blocked = false; flush()
    }
    func centralManagerDidUpdateState(_ central: CBCentralManager) {
        guard central === self.central else { return }
        if central.state == .poweredOn { scan() }
        else { status = "Bluetooth unavailable (\(central.state.rawValue))" }
    }
    private func scan() {
        guard let central = central, central.state == .poweredOn else { return }
        status = "Looking for a host…"
        central.scanForPeripherals(withServices: [Self.service],
                                   options: [CBCentralManagerScanOptionAllowDuplicatesKey: false])
    }
    func centralManager(_ central: CBCentralManager, didDiscover peripheral: CBPeripheral,
                        advertisementData: [String: Any], rssi RSSI: NSNumber) {
        guard remote == nil else { return }
        central.stopScan()
        remote = peripheral; peripheral.delegate = self
        status = "Connecting…"
        central.connect(peripheral)
    }
    func centralManager(_ central: CBCentralManager, didConnect peripheral: CBPeripheral) {
        peripheral.discoverServices([Self.service])
    }
    func centralManager(_ central: CBCentralManager, didFailToConnect peripheral: CBPeripheral, error: Error?) {
        remote = nil; scan()
    }
    func centralManager(_ central: CBCentralManager, didDisconnectPeripheral peripheral: CBPeripheral, error: Error?) {
        remote = nil; characteristic = nil; stopVoice()
        status = "Disconnected · reconnecting…"
        let id = sessionID
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in
            guard let self = self, self.sessionID == id else { return }
            self.scan()
        }
    }
    func peripheral(_ peripheral: CBPeripheral, didDiscoverServices error: Error?) {
        guard let service = peripheral.services?.first(where: { $0.uuid == Self.service }) else {
            status = "Voice service unavailable"; return
        }
        peripheral.discoverCharacteristics([Self.audioID], for: service)
    }
    func peripheral(_ peripheral: CBPeripheral, didDiscoverCharacteristicsFor service: CBService, error: Error?) {
        guard let ch = service.characteristics?.first(where: { $0.uuid == Self.audioID }) else {
            status = "Voice characteristic unavailable"; return
        }
        guard peripheral.maximumWriteValueLength(for: .withoutResponse) >= VoiceCodec.packetSize else {
            status = "Bluetooth packet size too small"; return
        }
        characteristic = ch
        peripheral.setNotifyValue(true, for: ch)
    }
    func peripheral(_ peripheral: CBPeripheral, didUpdateNotificationStateFor ch: CBCharacteristic, error: Error?) {
        if let error = error { status = error.localizedDescription; return }
        if ch.isNotifying { startVoice() }
    }
    func peripheral(_ peripheral: CBPeripheral, didUpdateValueFor ch: CBCharacteristic, error: Error?) {
        if let data = ch.value { voice.play(data) }
    }
    func peripheralIsReady(toSendWriteWithoutResponse peripheral: CBPeripheral) { flush() }
    private func startVoice() {
        guard !active else { return }
        do {
            try voice.start()
            active = true; blocked = false
            status = "Connected · offline voice"
        } catch { status = "Audio failed: \(error.localizedDescription)" }
    }
    private func enqueue(_ packet: Data) {
        guard active, !muted else { return }
        if pending.count >= 3 { pending.removeFirst() }
        pending.append(packet); flush()
    }
    private func flush() {
        while let packet = pending.first {
            if hosting {
                guard let peripheral = peripheral, let ch = characteristic as? CBMutableCharacteristic,
                      let subscriber = subscriber, !blocked else { return }
                if !peripheral.updateValue(packet, for: ch, onSubscribedCentrals: [subscriber]) {
                    blocked = true; return
                }
            } else {
                guard let remote = remote, let ch = characteristic, remote.canSendWriteWithoutResponse else { return }
                remote.writeValue(packet, for: ch, type: .withoutResponse)
            }
            pending.removeFirst()
        }
    }
    private func stopVoice() {
        active = false; blocked = false; pending.removeAll()
        voice.stop()
    }
    func end() {
        sessionID = UUID()
        stopVoice()
        if let remote = remote { central?.cancelPeripheralConnection(remote) }
        central?.stopScan(); central?.delegate = nil
        peripheral?.stopAdvertising(); peripheral?.removeAllServices(); peripheral?.delegate = nil
        remote = nil; subscriber = nil; characteristic = nil
        central = nil; peripheral = nil
        muted = false; status = "Ready"
    }
}
