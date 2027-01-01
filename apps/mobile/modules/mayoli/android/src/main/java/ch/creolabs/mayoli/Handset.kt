package ch.creolabs.mayoli

import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiNetworkSpecifier
import android.os.PatternMatcher
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import androidx.biometric.BiometricManager.Authenticators.BIOMETRIC_WEAK
import androidx.biometric.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import androidx.biometric.BiometricPrompt
import androidx.fragment.app.FragmentActivity
import ch.creolabs.mayoli.core.Failure
import ch.creolabs.mayoli.core.Phone
import java.io.File
import java.io.FileOutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.nio.file.Files
import java.nio.file.NoSuchFileException
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.security.KeyStore
import java.util.concurrent.CompletableFuture
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val KEYSTORE = "AndroidKeyStore"
private const val KEY = "mayoli"
private const val CIPHER = "AES/GCM/NoPadding"
private const val NONCE_BYTES = 12
private const val TAG_BITS = 128
private const val WIFI_TIMEOUT_MS = 60_000
private const val DOWNLOAD_TIMEOUT_MS = 30_000

class Handset(
  context: Context,
  private val activity: () -> Activity?,
  private val publish: (String) -> Unit
) : Phone {
  private val vault = context.noBackupFilesDir.toPath().resolve("settings")
  private val connectivity =
    context.applicationContext.getSystemService(ConnectivityManager::class.java)
  private val activities = context.getSystemService(ActivityManager::class.java)
  private var robotWifi: ConnectivityManager.NetworkCallback? = null
  @Volatile private var download: HttpURLConnection? = null

  override fun load(): ByteArray? = guarded {
    val sealed = try {
      Files.readAllBytes(vault)
    } catch (_: NoSuchFileException) {
      return@guarded null
    }
    val cipher = Cipher.getInstance(CIPHER)
    cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, sealed, 0, NONCE_BYTES))
    cipher.doFinal(sealed, NONCE_BYTES, sealed.size - NONCE_BYTES)
  }

  override fun save(settings: ByteArray) = guarded {
    val cipher = Cipher.getInstance(CIPHER)
    cipher.init(Cipher.ENCRYPT_MODE, key())
    val sealed = cipher.iv + cipher.doFinal(settings)
    val draft = vault.resolveSibling("settings.new")
    FileOutputStream(draft.toFile()).use {
      it.write(sealed)
      it.fd.sync()
    }
    Files.move(draft, vault, ATOMIC_MOVE)
    Unit
  }

  private fun <T> guarded(work: () -> T): T =
    runCatching(work).getOrElse { throw Failure.Vault("keystore") }

  private fun key(): SecretKey {
    val store = KeyStore.getInstance(KEYSTORE).apply { load(null) }
    (store.getKey(KEY, null) as? SecretKey)?.let { return it }
    val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
    val spec = KeyGenParameterSpec.Builder(KEY, purposes)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .build()
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
      .apply { init(spec) }
      .generateKey()
  }

  override fun authenticate(reason: String): Boolean {
    val screen = activity() as? FragmentActivity ?: return false
    val answer = CompletableFuture<Boolean>()
    val callback = object : BiometricPrompt.AuthenticationCallback() {
      override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
        answer.complete(true)
      }

      override fun onAuthenticationError(code: Int, message: CharSequence) {
        answer.complete(false)
      }
    }
    val prompt = BiometricPrompt.PromptInfo.Builder()
      .setTitle(reason)
      .setAllowedAuthenticators(BIOMETRIC_WEAK or DEVICE_CREDENTIAL)
      .build()
    screen.runOnUiThread {
      runCatching {
        check(!screen.supportFragmentManager.isStateSaved)
        BiometricPrompt(screen, screen.mainExecutor, callback).authenticate(prompt)
      }.onFailure { answer.complete(false) }
    }
    return answer.get()
  }

  override fun joinWifi(prefix: String, password: String): Boolean {
    leaveWifi()
    val joined = CompletableFuture<Boolean>()
    val callback = object : ConnectivityManager.NetworkCallback() {
      override fun onAvailable(robot: Network) {
        joined.complete(connectivity.bindProcessToNetwork(robot))
      }

      override fun onUnavailable() {
        joined.complete(false)
      }

      override fun onLost(robot: Network) {
        connectivity.bindProcessToNetwork(null)
      }
    }
    robotWifi = callback
    runCatching {
      val robot = WifiNetworkSpecifier.Builder()
        .setSsidPattern(PatternMatcher(prefix, PatternMatcher.PATTERN_PREFIX))
        .setWpa2Passphrase(password)
        .build()
      val request = NetworkRequest.Builder()
        .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
        .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
        .setNetworkSpecifier(robot)
        .build()
      connectivity.requestNetwork(request, callback, WIFI_TIMEOUT_MS)
    }.onFailure {
      robotWifi = null
      return false
    }
    return joined.get().also { if (!it) leaveWifi() }
  }

  override fun leaveWifi() {
    val callback = robotWifi ?: return
    robotWifi = null
    connectivity.bindProcessToNetwork(null)
    connectivity.unregisterNetworkCallback(callback)
  }

  override fun changed(state: String) {
    runCatching { publish(state) }
  }

  override fun download(url: String, file: String): Boolean = runCatching {
    val part = File(file)
    val connection = URL(url).openConnection() as HttpURLConnection
    connection.connectTimeout = DOWNLOAD_TIMEOUT_MS
    connection.readTimeout = DOWNLOAD_TIMEOUT_MS
    if (part.length() > 0) connection.setRequestProperty("Range", "bytes=${part.length()}-")
    download = connection
    val resumes = connection.responseCode == HttpURLConnection.HTTP_PARTIAL
    check(resumes || connection.responseCode == HttpURLConnection.HTTP_OK)
    connection.inputStream.use { input ->
      FileOutputStream(part, resumes).use { input.copyTo(it) }
    }
  }.also { download = null }.isSuccess

  override fun stopDownload() {
    download?.disconnect()
  }

  override fun freeMemory(): ULong {
    val memory = ActivityManager.MemoryInfo().also(activities::getMemoryInfo)
    return (memory.availMem - memory.threshold).coerceAtLeast(0).toULong()
  }
}
