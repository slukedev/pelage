# JNI: RegisterNatives binds NativeBridge's methods by name, and Rust calls the activity's
# @Keep methods by name; neither may be renamed or removed.
-keepclasseswithmembernames,includedescriptorclasses class dev.sluke.nativegpui.** { native <methods>; }
-keep @androidx.annotation.Keep class dev.sluke.nativegpui.** { *; }
-keepclassmembers class dev.sluke.nativegpui.** { @androidx.annotation.Keep *; }
