import ExpoModulesCore

public final class MayoliModule: Module {
  private var mayoli: Mayoli?

  public func definition() -> ModuleDefinition {
    Name("Mayoli")
    Events("state")

    Function("open") { () -> String in
      if let mayoli = self.mayoli {
        return mayoli.state()
      }
      let folder = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
      let handset = Handset { [weak self] state in
        self?.sendEvent("state", ["state": state])
      }
      let mayoli = try Mayoli.open(
        folder: folder.appendingPathComponent("games").path, phone: handset)
      self.mayoli = mayoli
      return mayoli.state()
    }

    Function("send") { (command: String) in
      try self.mayoli?.send(command: command)
    }

    OnAppEntersForeground {
      try? self.mayoli?.setVisible(visible: true)
    }

    OnAppEntersBackground {
      try? self.mayoli?.setVisible(visible: false)
    }

    OnDestroy {
      self.mayoli = nil
    }
  }
}
