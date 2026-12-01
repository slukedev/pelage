plugins {
    alias(libs.plugins.android.application)
}

// The example whose library this APK packages: `scripts/android/build.sh <example>` builds
// lib<example>.so into build/rust/<abi>/ and passes -PngExample=<example>.
val ngExample = providers.gradleProperty("ngExample").orElse("android_smoke").get()
require(Regex("[a-z0-9_]{1,64}").matches(ngExample)) { "ngExample must be an example's name" }
val appIdPrefix = providers.environmentVariable("ANDROID_APP_ID_PREFIX").orElse("dev.sluke.nativegpui").get()

android {
    namespace = "dev.sluke.nativegpui.sample"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "$appIdPrefix.$ngExample"
        minSdk = 31
        targetSdk = 36
        versionCode = 1
        versionName = "0.1"
        manifestPlaceholders["ngLib"] = ngExample
        manifestPlaceholders["ngLabel"] = ngExample.split('_').joinToString(" ") { part ->
            part.replaceFirstChar { it.uppercase() }
        }
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    sourceSets {
        getByName("main") {
            jniLibs.directories.add(layout.buildDirectory.dir("rust").get().asFile.path)
        }
    }

    // Uncompressed and 16 KB aligned in the APK, loaded straight from it.
    packaging { jniLibs { useLegacyPackaging = false } }

    buildTypes {
        release {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }
}

kotlin { jvmToolchain(21) }

dependencies {
    implementation(project(":nativegpui"))
}
