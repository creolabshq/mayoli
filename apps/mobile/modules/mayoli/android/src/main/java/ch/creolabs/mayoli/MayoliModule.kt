package ch.creolabs.mayoli

import ch.creolabs.mayoli.core.Mayoli
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File
import java.util.concurrent.Executors

class MayoliModule : Module() {
  private var mayoli: Mayoli? = null
  private var visible = true
  private val visibility = Executors.newSingleThreadExecutor()

  override fun definition() = ModuleDefinition {
    Name("Mayoli")
    Events("state")

    Function("open") {
      val context = requireNotNull(appContext.reactContext)
      val opened = mayoli ?: Mayoli.open(
        File(context.noBackupFilesDir, "games").path,
        File(context.noBackupFilesDir, "models").path,
        Handset(context, { appContext.currentActivity }) { state ->
          sendEvent("state", mapOf("state" to state))
        }
      ).also(::start)
      opened.state()
    }

    Function("send") { command: String ->
      mayoli?.send(command)
    }

    OnActivityEntersForeground {
      show(true)
    }

    OnActivityEntersBackground {
      show(false)
    }

    OnDestroy {
      val closing = mayoli
      mayoli = null
      visibility.execute { closing?.close() }
      visibility.shutdown()
    }
  }

  private fun start(opened: Mayoli) {
    visibility.submit {
      mayoli = opened
      if (!visible) opened.setVisible(false)
    }.get()
  }

  private fun show(visible: Boolean) {
    if (visibility.isShutdown) return
    visibility.execute {
      this.visible = visible
      runCatching { mayoli?.setVisible(visible) }
    }
  }
}
