# Dependencies and attribution

## Application-owned code

The web client has no runtime package dependencies. The Node service uses Node.js built-in modules. Rust dependencies and minimum versions are declared in the workspace and crate `Cargo.toml` files and pinned by `Cargo.lock`.

The Android prototype uses Gradle/Kotlin and Android platform APIs; the iOS prototype uses Swift and Apple platform frameworks. Check the respective Gradle dependency reports and Apple SDK terms when producing binaries.

## License review

The repository's own source is MIT licensed. Rust crates and mobile toolchains may use MIT, Apache-2.0, BSD, or other terms. Before redistributing a release binary, review the resolved dependency licenses and include any required notices. Useful commands include:

```sh
cargo tree --workspace
cd native/android
gradle :app:dependencies
```

No proprietary map tiles, album art, music catalog content, or third-party brand assets are bundled. Runtime music providers and map services need separate terms, API credentials, and attribution if added later.
