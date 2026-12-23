plugins {
    id("com.android.application") version "8.13.2"
    id("org.jetbrains.kotlin.android") version "2.2.21"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.21"
}

// The app's version is the workspace version in Cargo.toml, which the release
// tag must match. The version code follows from it: major, minor and patch in
// three digits each, so every release installs over the one before.
val workspaceVersion = rootDir.resolve("../Cargo.toml").readLines()
    .dropWhile { it.trim() != "[workspace.package]" }
    .firstNotNullOfOrNull { Regex("""^version\s*=\s*"([^"]+)"""").find(it.trim())?.groupValues?.get(1) }
    ?: error("Cargo.toml has no [workspace.package] version")
val releaseVersionCode = Regex("""^(\d+)\.(\d+)\.(\d+)""").find(workspaceVersion)?.destructured
    ?.let { (major, minor, patch) -> major.toInt() * 1_000_000 + minor.toInt() * 1_000 + patch.toInt() }
    ?: error("Workspace version $workspaceVersion is not semver")
tasks.register("printAndroidVersion") {
    group = "help"
    description = "Prints the Android version name and code, for release checks."
    doLast {
        println("versionName=$workspaceVersion")
        println("versionCode=$releaseVersionCode")
    }
}

android {
    namespace = "io.narl.protonsift"
    compileSdk = 36
    ndkVersion = "30.0.16248370"
    buildToolsVersion = "37.0.0"
    defaultConfig {
        applicationId = "io.narl.protonsift"
        manifestPlaceholders["appLabel"] = "Proton Sift"
        minSdk = 30
        targetSdk = 36
        versionCode = releaseVersionCode
        versionName = workspaceVersion
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    // Keys stay outside the checkout: scripts/build-signed-android.py and the
    // release workflow pass them in the environment. Without them, a release
    // build is unsigned.
    signingConfigs {
        create("fromEnvironment") {
            providers.environmentVariable("PS_ANDROID_KEYSTORE").orNull?.let { storeFile = file(it) }
            storePassword = providers.environmentVariable("PS_ANDROID_STORE_PASSWORD").orNull
            keyAlias = providers.environmentVariable("PS_ANDROID_KEY_ALIAS").orNull
            keyPassword = providers.environmentVariable("PS_ANDROID_KEY_PASSWORD").orNull
            storeType = "PKCS12"
        }
    }
    buildTypes {
        // A debug build installs beside the release rather than conflicting
        // with it: it has its own package and signing key.
        debug {
            applicationIdSuffix = ".debug"
            versionNameSuffix = "-debug"
            manifestPlaceholders["appLabel"] = "Proton Sift Debug"
        }
        release {
            if (providers.environmentVariable("PS_ANDROID_KEYSTORE").isPresent) {
                signingConfig = signingConfigs.getByName("fromEnvironment")
            }
        }
    }
    buildFeatures { compose = true }
    testOptions.unitTests.isIncludeAndroidResources = true
    sourceSets["main"].apply {
        java.srcDir("build/generated/bridge")
        jniLibs.srcDir("build/generated/jni")
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
kotlin { jvmToolchain(17) }
dependencies {
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.9.4")
    implementation("net.java.dev.jna:jna:5.17.0") { artifact { type = "aar" } }
    implementation(platform("androidx.compose:compose-bom:2026.06.00"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
}

val testAndroidRuntime by configurations.creating { isTransitive = false }
dependencies {
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.16")
    testImplementation("androidx.test:core:1.7.0")
    testImplementation("androidx.test:runner:1.7.0")
    testImplementation(platform("androidx.compose:compose-bom:2026.06.00"))
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
    testAndroidRuntime("org.robolectric:android-all-instrumented:14-robolectric-10818077-i7")
}
tasks.withType<Test>().configureEach {
    systemProperty("robolectric.offline", "true")
    doFirst {
        systemProperty("robolectric.dependency.dir", testAndroidRuntime.singleFile.parent)
    }
}
