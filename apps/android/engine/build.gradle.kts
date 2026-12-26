import org.gradle.process.ExecOperations
import javax.inject.Inject

plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.serialization)
}

/** Builds `crates/android` for the phone. */
abstract class CargoLibraries
    @Inject
    constructor(
        private val exec: ExecOperations,
    ) : DefaultTask() {
        @get:Internal
        abstract val workspace: DirectoryProperty

        @get:Internal
        abstract val ndk: DirectoryProperty

        @get:Input
        abstract val minSdk: Property<Int>

        /** The names Rust has for the ABIs. */
        @get:Input
        abstract val targets: MapProperty<String, String>

        @get:OutputDirectory
        abstract val libraries: DirectoryProperty

        init {
            // Cargo knows better than Gradle what a change concerns.
            outputs.upToDateWhen { false }
        }

        @TaskAction
        fun build() {
            val version = ndk.get().asFile.name
            val computer =
                ndk
                    .get()
                    .dir("toolchains/llvm/prebuilt")
                    .asFile
                    .listFiles()
                    ?.singleOrNull()
                    ?: throw GradleException("The Android NDK is missing: `sdkmanager \"ndk;$version\"` installs it.")
            targets.get().forEach { (abi, target) ->
                val linker = computer.resolve("bin/$target${minSdk.get()}-clang")
                exec.exec {
                    workingDir(workspace)
                    environment("CARGO_TARGET_${target.uppercase().replace('-', '_')}_LINKER", linker)
                    // Found by the PATH of whoever runs Gradle, which its daemon may have been started without.
                    commandLine("/usr/bin/env", "cargo", "build", "--locked", "--package", "elea-android", "--quiet")
                    args("--profile", "phone", "--target", target, "--target-dir", "target")
                }
                val library = workspace.file("target/$target/phone/libelea_android.so").get().asFile
                library.copyTo(libraries.file("$abi/${library.name}").get().asFile, overwrite = true)
            }
        }
    }

val workspaceDirectory: Directory = layout.settingsDirectory.dir("../..")

android {
    namespace = "elea.engine"
    compileSdk = 37
    ndkVersion =
        libs.versions.ndk
            .get()

    defaultConfig {
        minSdk = 29
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    lint {
        warningsAsErrors = true
        disable +=
            setOf("AndroidGradlePluginVersion", "GradleDependency", "NewerVersionAvailable", "ObsoleteLintCustomCheck")
    }
}

androidComponents {
    val libraries =
        tasks.register<CargoLibraries>("cargoLibraries") {
            workspace = workspaceDirectory
            ndk = sdkComponents.sdkDirectory.map { it.dir("ndk/${android.ndkVersion}") }
            minSdk = android.defaultConfig.minSdk
            targets = mapOf("arm64-v8a" to "aarch64-linux-android", "x86_64" to "x86_64-linux-android")
        }
    onVariants { it.sources.jniLibs?.addGeneratedSourceDirectory(libraries, CargoLibraries::libraries) }
}

// Unit tests run on the computer, with the library built for it.
val cargoTestLibrary =
    tasks.register<Exec>("cargoTestLibrary") {
        workingDir(workspaceDirectory)
        commandLine(
            "/usr/bin/env",
            "cargo",
            "build",
            "--locked",
            "--package",
            "elea-android",
            "--target-dir",
            "target",
            "--quiet",
        )
    }

tasks.withType<Test>().configureEach {
    dependsOn(cargoTestLibrary)
    val built = workspaceDirectory.dir("target/debug")
    inputs.file(built.file("libelea_android.so")).withPathSensitivity(PathSensitivity.NONE)
    systemProperty("java.library.path", built.asFile.path)
}

kotlin {
    explicitApi()
    compilerOptions {
        allWarningsAsErrors = true
    }
}

dependencies {
    api(project(":core"))
    implementation(libs.kotlinx.serialization.json)

    testImplementation(libs.junit)
}
