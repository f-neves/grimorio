import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

// MLKIT=play baixa o modelo pelo Google Play Services; o padrão leva o modelo no APK.
val mlkit = providers.environmentVariable("MLKIT").getOrElse("bundled")

// OPENCV=4.14.0-min usa a montagem reduzida de `opencv/montar.sh`; o padrão é a oficial.
val opencv = providers.environmentVariable("OPENCV").getOrElse("4.14.0")

android {
    namespace = "com.neves.cardscanner"
    compileSdk = 37

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
        buildConfigField("String", "MLKIT", "\"$mlkit\"")
    }

    buildFeatures { buildConfig = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
}

kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_11 } }

dependencies {
    val camerax = "1.7.0"
    implementation("androidx.core:core-ktx:1.9.0")
    implementation("androidx.appcompat:appcompat:1.6.0")
    implementation("androidx.camera:camera-core:$camerax")
    implementation("androidx.camera:camera-camera2:$camerax")
    implementation("androidx.camera:camera-lifecycle:$camerax")
    implementation("androidx.camera:camera-view:$camerax")
    if (mlkit == "play") {
        implementation("com.google.android.gms:play-services-mlkit-text-recognition:19.0.2")
    } else {
        implementation("com.google.mlkit:text-recognition:16.0.1")
    }
    implementation("org.opencv:opencv:$opencv")
    implementation(project(":tauri-android"))
}
