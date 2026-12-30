package ch.creolabs.mayoli

import ch.creolabs.mayoli.core.Mayoli
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File

class MayoliModule : Module() {
  private var mayoli: Mayoli? = null

  override fun definition() = ModuleDefinition {
    Name("Mayoli")
    Events("state")

    Function("open") {
      val opened = mayoli ?: Mayoli.open(
        File(files(), "games").path,
        Handset(files(), { appContext.currentActivity }) { state ->
          sendEvent("state", mapOf("state" to state))
        }
      ).also { mayoli = it }
      opened.state()
    }

    Function("send") { command: String ->
      mayoli?.send(command)
    }

    OnActivityEntersForeground {
      mayoli?.setVisible(true)
    }

    OnActivityEntersBackground {
      mayoli?.setVisible(false)
    }

    OnDestroy {
      mayoli?.close()
      mayoli = null
    }
  }

  private fun files() = requireNotNull(appContext.reactContext).noBackupFilesDir
}
