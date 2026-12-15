// Maven Central through Google's mirror first: Central answers GitHub's runner IPs with 429, and
// the plugin portal redirects there for everything it doesn't host itself, so a busy day failed
// configuration. Google's Maven holds AndroidX and the Android plugin's markers; the mirror holds
// everything else, the Kotlin plugin markers included. The portal and Central stay as fallbacks
// for anything the mirror hasn't caught up with; verification-metadata.xml checks every file
// whichever repository serves it.
pluginManagement {
    repositories {
        google()
        maven("https://maven-central.storage-download.googleapis.com/maven2/") {
            name = "MavenCentralMirror"
        }
        gradlePluginPortal()
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven("https://maven-central.storage-download.googleapis.com/maven2/") {
            name = "MavenCentralMirror"
        }
        mavenCentral()
    }
}

rootProject.name = "pelage-android"
include(":pelage", ":sample")
