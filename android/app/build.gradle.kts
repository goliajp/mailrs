plugins {
    // No `kotlin.android` here: since AGP 9.0 Kotlin support is built
    // into the Android plugin and applying the old one is an error.
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "jp.golia.mailrs"
    compileSdk = 37

    defaultConfig {
        applicationId = "jp.golia.mailrs"
        minSdk = 29
        targetSdk = 37
        // release builds pass the commit count of the tree they build, so
        // every package that reaches a phone says which build it is and a
        // later one installs over an earlier one
        versionCode = System.getenv("MAILRS_ANDROID_VERSION_CODE")?.toInt() ?: 1
        versionName = "0.1.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // A test that hangs must come back as a failure with a name.
        // One did not: the suite sat at 54 of 73 for fifty-two minutes
        // with the app spinning at full CPU, and the only thing that
        // ended it was killing the process by hand. Five minutes is
        // twenty times the slowest test here.
        testInstrumentationRunnerArguments["timeout_msec"] = "300000"
    }

    // The release key comes from the environment of the one lane that
    // signs (`scripts/android-build.sh release`); it is never in the repo.
    // Without it a release build comes out unsigned and cannot install.
    signingConfigs {
        create("release") {
            val keystore = System.getenv("MAILRS_ANDROID_KEYSTORE_FILE")
            if (keystore != null) {
                storeFile = file(keystore)
                storeType = "pkcs12"
                storePassword = System.getenv("MAILRS_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = "mailrs"
                keyPassword = System.getenv("MAILRS_ANDROID_KEYSTORE_PASSWORD")
            }
        }
    }

    buildTypes {
        debug {
            // The only build that will take a server from an intent.
            buildConfigField("boolean", "ALLOW_SERVER_OVERRIDE", "true")
        }
        release {
            buildConfigField("boolean", "ALLOW_SERVER_OVERRIDE", "false")
            if (System.getenv("MAILRS_ANDROID_KEYSTORE_FILE") != null) {
                signingConfig = signingConfigs.getByName("release")
            }
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
            // The Rust workspace denies warnings; there is no reason the
            // client should be laxer about its own.
            allWarningsAsErrors.set(true)
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets["main"].kotlin.srcDir("src/main/kotlin")

    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.material3)
    implementation(libs.compose.material.icons)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.viewmodel.compose)
    implementation(libs.lifecycle.runtime.compose)
    implementation(libs.navigation.compose)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.okhttp)
    implementation(libs.core.ktx)

    debugImplementation(libs.compose.ui.tooling)
    testImplementation(libs.junit)
    implementation(libs.adaptive)
    implementation(libs.glance)
    implementation(libs.glance.material3)
    implementation(libs.splashscreen)
    implementation(libs.work.runtime)
    implementation(libs.unifiedpush.connector)
    androidTestImplementation(libs.work.testing)
    androidTestImplementation(libs.glance.testing)
    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.compose.ui.test.junit4)
    androidTestImplementation(libs.androidx.test.espresso.core)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    debugImplementation(libs.compose.ui.test.manifest)
}

/**
 * The certificate authority the debug build is told to trust.
 *
 * `src/debug/res/xml/network_security_config.xml` names
 * `@raw/mailrs_test_ca`, and a missing raw resource is a build failure
 * — so the build makes it rather than requiring somebody to have run a
 * script first. Generated **only when absent**, because the TLS mail
 * stub is started with the same certificates and regenerating under a
 * running stub would leave the two disagreeing.
 *
 * Not in git: see .gitignore.
 */
val testCaCert = layout.projectDirectory.file("src/debug/res/raw/mailrs_test_ca.pem")

val generateTestCa by tasks.registering {
    val out = testCaCert.asFile
    // Resolved at configuration time and captured as plain values: the
    // configuration cache cannot serialise a reference to the script
    // itself, and `project` is not available while a task runs.
    val script = rootProject.projectDir.parentFile
        .resolve("ios/Testing/make-test-ca.sh").absolutePath
    val scratch = File(System.getProperty("java.io.tmpdir"), "mailrs-test-ca")
    outputs.file(out)
    onlyIf { !out.exists() }
    doLast {
        ProcessBuilder(script, scratch.absolutePath)
            .redirectErrorStream(true)
            .start()
            .also { check(it.waitFor() == 0) { "make-test-ca.sh failed" } }
        out.parentFile.mkdirs()
        File(scratch, "ca.pem").copyTo(out, overwrite = true)
    }
}

tasks.matching { it.name == "preDebugBuild" || it.name == "preDebugAndroidTestBuild" }
    .configureEach { dependsOn(generateTestCa) }
