import Foundation
import LocalAuthentication
import NetworkExtension
import Security
import os

final class Handset: Phone, @unchecked Sendable {
  private let publish: (String) -> Void
  private let current = OSAllocatedUnfairLock<Download?>(initialState: nil)
  private let item: [CFString: Any] = [
    kSecClass: kSecClassGenericPassword,
    kSecAttrService: "ch.creolabs.mayoli",
    kSecAttrAccount: "settings",
  ]

  init(publish: @escaping (String) -> Void) {
    self.publish = publish
  }

  func load() throws -> Data? {
    var found: CFTypeRef?
    let query = item.merging([kSecReturnData: true]) { _, new in new }
    switch SecItemCopyMatching(query as CFDictionary, &found) {
    case errSecSuccess: return found as? Data
    case errSecItemNotFound: return nil
    default: throw Failure.Vault(message: "keychain")
    }
  }

  func save(settings: Data) throws {
    let value: [CFString: Any] = [
      kSecValueData: settings,
      kSecAttrAccessible: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
    ]
    var status = SecItemUpdate(item as CFDictionary, value as CFDictionary)
    if status == errSecItemNotFound {
      status = SecItemAdd(item.merging(value) { _, new in new } as CFDictionary, nil)
    }
    guard status == errSecSuccess else { throw Failure.Vault(message: "keychain") }
  }

  func authenticate(reason: String) -> Bool {
    wait { done in
      LAContext().evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) {
        accepted, _ in done(accepted)
      }
    }
  }

  func joinWifi(prefix: String, password: String) -> Bool {
    let configuration = NEHotspotConfiguration(
      ssidPrefix: prefix, passphrase: password, isWEP: false)
    configuration.joinOnce = true
    return wait { done in
      NEHotspotConfigurationManager.shared.apply(configuration) { error in
        let code = (error as? NSError)?.code
        done(code == nil || code == NEHotspotConfigurationError.alreadyAssociated.rawValue)
      }
    }
  }

  func leaveWifi() {
    let manager = NEHotspotConfigurationManager.shared
    manager.getConfiguredSSIDs { names in
      names.forEach(manager.removeConfiguration(forSSID:))
    }
  }

  func changed(state: String) {
    publish(state)
  }

  func download(url: String, file: String) -> Bool {
    guard let url = URL(string: url), let download = try? Download(file: file) else { return false }
    current.withLock { $0 = download }
    defer { current.withLock { $0 = nil } }
    return download.run(url)
  }

  func stopDownload() {
    current.withLock { $0 }?.stop()
  }

  func freeMemory() -> UInt64 {
    #if targetEnvironment(simulator)
      ProcessInfo.processInfo.physicalMemory
    #else
      UInt64(os_proc_available_memory())
    #endif
  }

  private func wait(_ start: (@escaping (Bool) -> Void) -> Void) -> Bool {
    let answered = DispatchSemaphore(value: 0)
    var answer = false
    start {
      answer = $0
      answered.signal()
    }
    answered.wait()
    return answer
  }
}
