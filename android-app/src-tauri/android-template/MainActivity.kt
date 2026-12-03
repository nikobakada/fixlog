package com.xiuji.repairtracker

import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.util.Base64
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import java.io.File

class MainActivity : TauriActivity() {
    private var wv: WebView? = null
    private var lastRootBackMs: Long = 0L

    private val backCallback = object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
            val view = wv
            if (view == null) {
                moveTaskToBack(true)
                return
            }
            view.evaluateJavascript(
                "(function(){ try { return window.__fixlogBack ? window.__fixlogBack() : 'ROOT'; } catch(e) { return 'ROOT'; } })()"
            ) { res ->
                if (res != null && res.contains("HANDLED")) {
                    lastRootBackMs = 0L
                } else {
                    val now = System.currentTimeMillis()
                    if (now - lastRootBackMs < 2000L) {
                        lastRootBackMs = 0L
                        moveTaskToBack(true)
                    } else {
                        lastRootBackMs = now
                        Toast.makeText(this@MainActivity, "再返回一次回到桌面", Toast.LENGTH_SHORT).show()
                    }
                }
            }
        }
    }

    private fun ensureBackCallbackTop() {
        backCallback.remove()
        backCallback.isEnabled = true
        onBackPressedDispatcher.addCallback(this, backCallback)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ensureBackCallbackTop()
    }

    override fun onResume() {
        super.onResume()
        ensureBackCallbackTop()
    }

    override fun onWebViewCreate(webView: WebView) {
        super.onWebViewCreate(webView)
        this.wv = webView
        webView.overScrollMode = WebView.OVER_SCROLL_NEVER
        webView.isVerticalScrollBarEnabled = false
        webView.isHorizontalScrollBarEnabled = false
        webView.addJavascriptInterface(FixLogNativeBridge(this), "FixLogNative")
        webView.postDelayed({
            if (!isDestroyed && !isFinishing) {
                ensureBackCallbackTop()
            }
        }, 300)
    }
}

class FixLogNativeBridge(private val activity: MainActivity) {

    @JavascriptInterface
    fun dialPhone(rawPhone: String): Boolean {
        val cleaned = rawPhone.filter {
            it.isDigit() || it == '+' || it == '*' || it == '#' || it == ',' || it == ';' || it == '-'
        }
        if (cleaned.isEmpty()) return false
        activity.runOnUiThread {
            try {
                val uri = Uri.fromParts("tel", cleaned, null)
                val intent = Intent(Intent.ACTION_DIAL, uri)
                activity.startActivity(intent)
            } catch (e: Exception) {
                Toast.makeText(activity, "无法打开拨号盘: ${e.message}", Toast.LENGTH_SHORT).show()
            }
        }
        return true
    }

    @JavascriptInterface
    fun copyText(label: String, text: String): Boolean {
        activity.runOnUiThread {
            try {
                val cm = activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                cm.setPrimaryClip(ClipData.newPlainText(label, text))
            } catch (_: Exception) {
            }
        }
        return true
    }

    @JavascriptInterface
    fun shareText(title: String, text: String): Boolean {
        activity.runOnUiThread {
            try {
                val sendIntent = Intent(Intent.ACTION_SEND).apply {
                    type = "text/plain"
                    putExtra(Intent.EXTRA_SUBJECT, title)
                    putExtra(Intent.EXTRA_TEXT, text)
                }
                activity.startActivity(Intent.createChooser(sendIntent, title))
            } catch (e: Exception) {
                Toast.makeText(activity, "无法调起系统分享: ${e.message}", Toast.LENGTH_SHORT).show()
            }
        }
        return true
    }

    @JavascriptInterface
    fun saveToDownloads(filename: String, mimeType: String, content: String): String {
        return writeToDownloads(filename, mimeType, content.toByteArray(Charsets.UTF_8))
    }

    @JavascriptInterface
    fun saveToDownloadsBase64(filename: String, mimeType: String, base64: String): String {
        return try {
            val bytes = Base64.decode(base64, Base64.DEFAULT)
            writeToDownloads(filename, mimeType, bytes)
        } catch (e: Exception) {
            "ERR:${e.message ?: "解码文件内容失败"}"
        }
    }

    @JavascriptInterface
    fun shareExportFile(filename: String, mimeType: String, base64: String, title: String): String {
        return try {
            val bytes = Base64.decode(base64, Base64.DEFAULT)
            val uri = writeToDownloadsUri(filename, mimeType, bytes)
                ?: return "ERR:保存文件失败"
            activity.runOnUiThread {
                try {
                    val sendIntent = Intent(Intent.ACTION_SEND).apply {
                        type = mimeType
                        putExtra(Intent.EXTRA_STREAM, uri)
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }
                    activity.startActivity(Intent.createChooser(sendIntent, title))
                } catch (e: Exception) {
                    Toast.makeText(activity, "无法调起分享: ${e.message}", Toast.LENGTH_SHORT).show()
                }
            }
            "OK:已调起分享"
        } catch (e: Exception) {
            "ERR:${e.message ?: "分享失败"}"
        }
    }

    private fun writeToDownloads(filename: String, mimeType: String, bytes: ByteArray): String {
        val uri = writeToDownloadsUri(filename, mimeType, bytes)
            ?: return "ERR:保存文件失败"
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            "OK:Download/FixLog/$filename"
        } else {
            "OK:${uri.path ?: filename}"
        }
    }

    private fun writeToDownloadsUri(filename: String, mimeType: String, bytes: ByteArray): Uri? {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val resolver = activity.contentResolver
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, filename)
                    put(MediaStore.Downloads.MIME_TYPE, mimeType)
                    put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/FixLog")
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                    ?: return null
                resolver.openOutputStream(uri)?.use { out ->
                    out.write(bytes)
                    out.flush()
                } ?: return null
                values.clear()
                values.put(MediaStore.Downloads.IS_PENDING, 0)
                resolver.update(uri, values, null, null)
                uri
            } else {
                val dir = activity.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS)
                    ?: activity.filesDir
                if (!dir.exists()) {
                    dir.mkdirs()
                }
                val file = File(dir, filename)
                file.writeBytes(bytes)
                Uri.fromFile(file)
            }
        } catch (e: Exception) {
            null
        }
    }
}
