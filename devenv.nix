{
  pkgs,
  ...
}:

{
  dotenv.enable = true;

  # C codecs (libwebp) for wasm32-unknown-unknown: an unwrapped clang (the
  # wrapped one only targets the host), llvm-ar, and libc headers from
  # wasi-libc. The few libc functions the codecs call are provided by
  # `imgpipe`'s `wasm-libc-shim` feature; threads are compiled out.
  env = {
    CC_wasm32_unknown_unknown = "${pkgs.llvmPackages.clang-unwrapped}/bin/clang";
    AR_wasm32_unknown_unknown = "${pkgs.llvmPackages.bintools-unwrapped}/bin/llvm-ar";
    CFLAGS_wasm32_unknown_unknown = "-isystem ${pkgs.pkgsCross.wasi32.wasilibc.dev}/include/wasm32-wasip1 -O2 -UWEBP_USE_THREAD -U_THREAD_SAFE";
  };

  packages =
    with pkgs;
    [
      just
      python3
      brotli
      cargo-audit
      cargo-deny
      cargo-expand
      cargo-hack
      cargo-release
      cargo-semver-checks
      cargo-watch
      nodejs
    ];

  dioxus = {
    enable = true;
  };

  wrangler = {
    enable = true;
  };

  languages = {
    rust = {
      enable = true;
      channel = "stable";
      targets = [
        "wasm32-unknown-unknown"
      ];

      # lld.enable = true;
    };
  };

}
