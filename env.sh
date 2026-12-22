# . ./env.sh host|sf8008 : compiler, sysroot and cargo target for one device
B=$HOME/bitbake-builds/master/builds
case $1 in
host) W=$(ls -d $B/umbriel/tmp/work/corei7-64-oe-linux/neutrino/*/ | tail -1); T=x86_64-unknown-linux-gnu; X=x86_64-oe-linux; F="-m64 -march=nehalem" ;;
sf8008) W=$(ls -d $B/neutrino-sf8008-mainline/tmp/work/*/neutrino/*/ 2>/dev/null | tail -1); T=aarch64-unknown-linux-gnu; X=aarch64-oe-linux; F="-mcpu=cortex-a53+crc" ;;
*) echo "usage: . ./env.sh host|sf8008"; return 1 ;;
esac
W=${W%/}; S=$W/recipe-sysroot; N=$W/recipe-sysroot-native
[ -d "$S/usr/include" ] || { echo "no sysroot in $W: the image build has not reached neutrino yet"; return 1; }
export PATH=$HOME/.cache/neutrino-next/rust/bin:$N/usr/bin/$X:$PATH
export CARGO_BUILD_TARGET=$T NN_SYSROOT=$S
u=$(echo $T | tr a-z- A-Z_); l=$(echo $T | tr - _)
export CARGO_TARGET_${u}_LINKER=$X-gcc
export CARGO_TARGET_${u}_RUSTFLAGS="-Clink-arg=--sysroot=$S"
export CC_$l="$X-gcc" CXX_$l="$X-g++" AR_$l="$X-ar"
export CFLAGS_$l="$F --sysroot=$S" CXXFLAGS_$l="$F --sysroot=$S"
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR=$S PKG_CONFIG_PATH= PKG_CONFIG_LIBDIR=$S/usr/lib/pkgconfig:$S/usr/share/pkgconfig
# host tools of cargo (build scripts) use the compiler of the PC
export CARGO_TARGET_APPLIES_TO_HOST=false HOST_CC=/usr/bin/gcc HOST_CXX=/usr/bin/g++ CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-8}
