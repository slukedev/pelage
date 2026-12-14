pluginManagement {
    // The portal before Maven Central: a plugin marker has no jar, and once its cached miss is
    // a day old Gradle asks again. The portal answers 404 itself; Central answers misses from
    // busy IPs (CI runners) with 429, which Gradle reports as the plugin not being found.
    repositories {
        google()
        gradlePluginPortal()
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "pelage-android"
include(":pelage", ":sample")
