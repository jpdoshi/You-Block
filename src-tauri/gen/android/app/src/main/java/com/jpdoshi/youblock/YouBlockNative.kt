package com.jpdoshi.youblock

object YouBlockNative {
    @JvmStatic external fun isReady(): Boolean
    @JvmStatic external fun shouldBlock(url: String, source: String, kind: String, method: String): Boolean
    @JvmStatic external fun resetPageBlocked()
    @JvmStatic external fun getBlockedCounts(): Long
    @JvmStatic external fun getPageScript(): String
    @JvmStatic external fun resolveInput(input: String): String
    @JvmStatic external fun getSettingsJson(): String
    @JvmStatic external fun applySettingsJson(settingsJson: String, refresh: Boolean): String
}
