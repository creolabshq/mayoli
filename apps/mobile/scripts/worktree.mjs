import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, readdirSync, renameSync, rmSync } from "node:fs";
import { homedir, platform } from "node:os";
import { delimiter, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const app = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const root = resolve(app, "../..");
const target = join(root, "target");
const nativeModule = join(app, "modules/mayoli");
const [command, ...options] = process.argv.slice(2);
const offset = createHash("sha256").update(root).digest().readUInt16BE() % 1000;
const metroPort = String(8100 + offset);
const robotPort = String(47200 + offset);
const release = options.includes("--release");
const profile = release ? "release" : "debug";

const windows = platform() === "win32";
const quoted = (text) => (windows ? `"${text}"` : text);

const run = (program, args, { cwd = app, env = {} } = {}) => {
  const { status, error } = spawnSync(quoted(program), args.map(quoted), {
    cwd,
    env: { ...process.env, RCT_METRO_PORT: metroPort, EXPO_NO_TELEMETRY: "1", ...env },
    stdio: "inherit",
    shell: windows,
  });
  if (error) throw error;
  if (status !== 0) process.exit(status ?? 1);
};

const option = (name) => options.find((o) => o.startsWith(`--${name}=`))?.slice(name.length + 3);
const cargo = (args, env) => run("cargo", args, { cwd: root, env });

const ask = (program, ...args) => execFileSync(program, args, { encoding: "utf8" }).trim();

const androidSdk =
  process.env.ANDROID_HOME ??
  {
    darwin: join(homedir(), "Library/Android/sdk"),
    win32: join(process.env.LOCALAPPDATA ?? "", "Android/Sdk"),
  }[platform()] ??
  join(homedir(), "Android/Sdk");

const buildTools = () => {
  const env = {
    GGML_CPU_ARM_ARCH: "armv8.2-a+dotprod+fp16",
    GGML_CPU_REPACK: "OFF",
    GGML_METAL: "OFF",
  };
  const cmake = join(androidSdk, "cmake/3.22.1/bin");
  if (existsSync(cmake)) env.PATH = [process.env.PATH, cmake].join(delimiter);
  if (platform() === "darwin" && !process.env.LIBCLANG_PATH) {
    const xcode = ask("xcode-select", "-p");
    env.LIBCLANG_PATH = join(xcode, "Toolchains/XcodeDefault.xctoolchain/usr/lib");
  }
  return env;
};

const compile = (triple, env) => {
  run("rustup", ["target", "add", triple]);
  cargo(
    [
      "build",
      "--locked",
      "-p",
      "mayoli-mobile",
      "--features",
      "voice",
      "--target",
      triple,
      ...(release ? ["--release"] : []),
    ],
    { ...buildTools(), ...env },
  );
  return join(target, triple, profile);
};

const bindings = (library, language) => {
  const output = join(target, "bindings", language);
  rmSync(output, { recursive: true, force: true });
  cargo([
    "run",
    "--locked",
    "-p",
    "mayoli-mobile",
    "--features",
    "bindgen",
    "--bin",
    "bindgen",
    "--",
    "generate",
    library,
    "--language",
    language,
    "--out-dir",
    output,
    "--no-format",
  ]);
  return output;
};

const rustForIos = () => {
  const ios = join(nativeModule, "ios");
  const libraries = [
    ["aarch64-apple-ios-sim", "iphonesimulator"],
    ["aarch64-apple-ios", "iphoneos"],
  ].map(([triple, sdk]) => {
    const sysroot = ask("xcrun", "--sdk", sdk, "--show-sdk-path");
    const folder = compile(triple, {
      IPHONEOS_DEPLOYMENT_TARGET: "16.4",
      [`BINDGEN_EXTRA_CLANG_ARGS_${triple.replaceAll("-", "_")}`]: `-isysroot ${sysroot}`,
    });
    return join(folder, "libmayoli_mobile.a");
  });
  const swift = bindings(libraries[0], "swift");
  const headers = join(swift, "headers");
  mkdirSync(headers);
  renameSync(join(swift, "mayoli_mobileFFI.h"), join(headers, "mayoli_mobileFFI.h"));
  renameSync(join(swift, "mayoli_mobileFFI.modulemap"), join(headers, "module.modulemap"));
  const framework = join(ios, "MayoliRust.xcframework");
  rmSync(framework, { recursive: true, force: true });
  run("xcodebuild", [
    "-create-xcframework",
    ...libraries.flatMap((library) => ["-library", library, "-headers", headers]),
    "-output",
    framework,
  ]);
  cpSync(join(swift, "mayoli_mobile.swift"), join(ios, "generated/mayoli_mobile.swift"));
};

const rustForAndroid = () => {
  const generated = join(nativeModule, "android/build/generated");
  const ndk = join(androidSdk, "ndk/27.1.12297006");
  const prebuilt = join(ndk, "toolchains/llvm/prebuilt");
  const toolchain = join(
    prebuilt,
    readdirSync(prebuilt).find((name) => !name.startsWith(".")),
  );
  const tools = join(toolchain, "bin");
  const suffix = windows ? ".cmd" : "";
  const libraries = [
    ["aarch64-linux-android", "arm64-v8a"],
    ["x86_64-linux-android", "x86_64"],
  ].map(([triple, abi]) => {
    const name = triple.replaceAll("-", "_");
    const variable = `CARGO_TARGET_${name.toUpperCase()}`;
    const clang = join(tools, `${triple}29-clang${suffix}`);
    const folder = compile(triple, {
      ANDROID_NDK: ndk,
      ANDROID_PLATFORM: "android-29",
      CMAKE_ANDROID_ARCH_ABI: abi,
      CMAKE_ANDROID_NDK: ndk,
      CMAKE_SYSTEM_VERSION: "29",
      [`AR_${name}`]: join(tools, `llvm-ar${windows ? ".exe" : ""}`),
      [`BINDGEN_EXTRA_CLANG_ARGS_${name}`]: `--target=${triple}29 --sysroot=${join(toolchain, "sysroot")}`,
      [`CC_${name}`]: clang,
      [`CXX_${name}`]: join(tools, `${triple}29-clang++${suffix}`),
      [`${variable}_LINKER`]: clang,
      [`${variable}_RUSTFLAGS`]: "-C link-arg=-Wl,-z,max-page-size=16384",
    });
    const library = join(folder, "libmayoli_mobile.so");
    cpSync(library, join(generated, "jniLibs", abi, "libmayoli_mobile.so"));
    return library;
  });
  const kotlin = join(generated, "uniffi");
  rmSync(kotlin, { recursive: true, force: true });
  cpSync(bindings(libraries[0], "kotlin"), kotlin, { recursive: true });
};

const prebuild = (system) =>
  run("pnpm", ["exec", "expo", "prebuild", "--clean", "--platform", system, "--no-install"], {
    env: { EXPO_NO_GIT_STATUS: "1" },
  });

const signingForIos = () => {
  const { MAYOLI_IOS_TEAM, MAYOLI_IOS_PROFILE, MAYOLI_IOS_IDENTITY } = process.env;
  if (!MAYOLI_IOS_TEAM) return ["-allowProvisioningUpdates"];
  return [
    "CODE_SIGN_STYLE=Manual",
    `DEVELOPMENT_TEAM=${MAYOLI_IOS_TEAM}`,
    `PROVISIONING_PROFILE_SPECIFIER=${MAYOLI_IOS_PROFILE}`,
    `CODE_SIGN_IDENTITY=${MAYOLI_IOS_IDENTITY ?? "Apple Development"}`,
  ];
};

const commands = {
  start: () => run("pnpm", ["exec", "expo", "start", "--dev-client", "--port", metroPort]),
  robot: () =>
    cargo([
      "run",
      "-p",
      "mayoli-setup",
      "--example",
      "robot",
      "--",
      option("address") ?? `127.0.0.1:${robotPort}`,
    ]),
  rust: () => {
    if (!options.includes("--android")) rustForIos();
    if (!options.includes("--ios")) rustForAndroid();
  },
  ios: () => {
    rustForIos();
    prebuild("ios");
    run("pod", ["install"], { cwd: join(app, "ios") });
    const device = options.includes("--device");
    run("xcodebuild", [
      "-workspace",
      "ios/Mayoli.xcworkspace",
      "-scheme",
      "Mayoli",
      "-configuration",
      release ? "Release" : "Debug",
      "-sdk",
      device ? "iphoneos" : "iphonesimulator",
      "-destination",
      device ? "generic/platform=iOS" : "generic/platform=iOS Simulator",
      "-derivedDataPath",
      join(target, "ios"),
      "-quiet",
      ...(device ? signingForIos() : ["ARCHS=arm64"]),
      "build",
    ]);
  },
  android: () => {
    rustForAndroid();
    prebuild("android");
    run(
      join(app, "android", windows ? "gradlew.bat" : "gradlew"),
      [
        "--no-daemon",
        release ? "assembleRelease" : "assembleDebug",
        `-PreactNativeDevServerPort=${metroPort}`,
      ],
      { cwd: join(app, "android"), env: { ANDROID_HOME: androidSdk } },
    );
  },
};

if (!Object.hasOwn(commands, command)) {
  console.error(`Commandes : ${Object.keys(commands).join(", ")}`);
  process.exit(1);
}
console.log(`Metro ${metroPort}, robot simulé ${robotPort}`);
commands[command]();
