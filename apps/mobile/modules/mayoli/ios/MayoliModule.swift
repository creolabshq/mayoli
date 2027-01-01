import ExpoModulesCore
import UIKit
import os

public final class MayoliModule: Module {
  private var mayoli: Mayoli?
  private var pressure: NSObjectProtocol?
  private var visible = true
  private let visibility = DispatchQueue(label: "ch.creolabs.mayoli.visibility", qos: .userInitiated)

  public func definition() -> ModuleDefinition {
    Name("Mayoli")
    Events("state")

    Function("open") { () -> String in
      if let mayoli = self.mayoli {
        return mayoli.state()
      }
      let folder = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
      var models = folder.appendingPathComponent("models")
      try FileManager.default.createDirectory(at: models, withIntermediateDirectories: true)
      var local = URLResourceValues()
      local.isExcludedFromBackup = true
      try models.setResourceValues(local)
      let handset = Handset { [weak self] state in
        self?.sendEvent("state", ["state": state])
      }
      let mayoli = try Mayoli.open(
        games: folder.appendingPathComponent("games").path, models: models.path, phone: handset)
      try self.visibility.sync {
        self.mayoli = mayoli
        if !self.visible { try mayoli.setVisible(visible: false) }
      }
      return mayoli.state()
    }

    Function("send") { (command: String) in
      try self.mayoli?.send(command: command)
    }

    OnCreate {
      self.pressure = NotificationCenter.default.addObserver(
        forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main
      ) { [weak self] _ in
        self?.visibility.async { try? self?.mayoli?.runOutOfMemory() }
      }
    }

    OnAppEntersForeground {
      self.visibility.async { self.show(true) }
    }

    OnAppEntersBackground {
      let erasure = ErasureTime()
      self.visibility.async {
        self.show(false)
        erasure.end()
      }
    }

    OnDestroy {
      self.pressure.map(NotificationCenter.default.removeObserver)
      self.visibility.async { self.mayoli = nil }
    }
  }

  private func show(_ visible: Bool) {
    self.visible = visible
    try? mayoli?.setVisible(visible: visible)
  }
}

private final class ErasureTime: Sendable {
  private let task = OSAllocatedUnfairLock(initialState: UIBackgroundTaskIdentifier.invalid)

  init() {
    let started = UIApplication.shared.beginBackgroundTask { [weak self] in self?.end() }
    task.withLock { $0 = started }
  }

  func end() {
    let ended = task.withLock { task in
      defer { task = .invalid }
      return task
    }
    if ended != .invalid {
      UIApplication.shared.endBackgroundTask(ended)
    }
  }
}
