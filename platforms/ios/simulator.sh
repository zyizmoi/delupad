#!/bin/zsh
# Build Delu Pad for the iOS simulator, install it on a booted simulator and
# launch it (the retired design notes). Not a release path: no Xcode project,
# ad-hoc signed, debug unless PROFILE=release.
#
#   DELU_HOME=<temporary library> packaging/ios/simulator.sh [device]
#
# The device is a simulator name or UDID (default: the booted one). Console
# output goes to $LOG (default: target/ios/console.log).
set -e
cd "$(git rev-parse --show-toplevel)"
dev=${1:-booted}
profile=${PROFILE:-debug}
flag=(); [[ $profile == release ]] && flag=(--release)
# Only the app: the workspace's delu CLI embeds QuickJS, which has no iOS bindings.
IPHONEOS_DEPLOYMENT_TARGET=17.0 cargo build -p delu-pad --target aarch64-apple-ios-sim $flag
app="target/ios/$profile/Delu Pad.app"
mkdir -p "$app"
cp target/aarch64-apple-ios-sim/$profile/delu-pad "$app/delu-pad"
cp packaging/ios/Info.plist "$app/"
codesign --force --sign - "$app"
xcrun simctl install $dev "$app"
log=${LOG:-target/ios/console.log}
# simctl passes SIMCTL_CHILD_* to the app; an empty DELU_HOME would name no library.
[[ -n $DELU_HOME ]] && export SIMCTL_CHILD_DELU_HOME=$DELU_HOME
SIMCTL_CHILD_RUST_BACKTRACE=1 xcrun simctl launch --console-pty --terminate-running-process $dev app.delu.pad > $log 2>&1 &
echo "launched; console in $log"
