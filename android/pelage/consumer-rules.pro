# JNI: RegisterNatives binds NativeBridge's methods by name, and Rust calls the activity's
# @Keep methods by name; neither may be renamed or removed.
-keepclasseswithmembernames,includedescriptorclasses class dev.sluke.pelage.** { native <methods>; }
-keep @androidx.annotation.Keep class dev.sluke.pelage.** { *; }
-keepclassmembers class dev.sluke.pelage.** { @androidx.annotation.Keep *; }
