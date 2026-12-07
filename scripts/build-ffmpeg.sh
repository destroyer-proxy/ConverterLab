#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 2 || ${MSYSTEM:-} != MINGW64 ]]; then
  printf 'Usage from MSYS2 MINGW64: bash scripts/build-ffmpeg.sh SOURCE_DIR BUILD_DIR\n' >&2
  exit 2
fi

source_dir=$(cd "$1" && pwd)
mkdir -p "$2"
cd "$2"

# Keep the programs and DLLs separate from ConverterLab. Compile the supported
# local demuxers only. No network protocols or third-party input devices.
"$source_dir/configure" \
  --target-os=mingw32 --arch=x86_64 --cc=gcc --cxx=g++ \
  --disable-autodetect --disable-everything --disable-network \
  --disable-ffplay --disable-doc --disable-debug --disable-static \
  --disable-avdevice --enable-shared --enable-ffmpeg --enable-ffprobe \
  --enable-swscale --enable-swresample --enable-avfilter \
  --enable-w32threads --enable-protocol=file,pipe \
  --enable-libmp3lame --enable-libopenh264 --enable-libvpx \
  --enable-libopus --enable-libvorbis \
  --enable-demuxer=aac,aiff,asf,avi,flac,flv,gif,m4v,matroska,mov,mp3,mpegps,mpegvideo,ogg,wav \
  --enable-muxer=adts,aiff,asf,avi,flac,flv,gif,ipod,matroska,mov,mp3,mp4,mpeg2vob,ogg,opus,wav,webm \
  --enable-parser=aac,ac3,av1,flac,h263,h264,hevc,mpeg4video,mpegaudio,mpegvideo,opus,vorbis,vp8,vp9 \
  --enable-decoder=aac,aac_fixed,aac_latm,ac3,alac,av1,eac3,ffv1,flac,flv,gif,h263,h264,hevc,libvpx_vp8,libvpx_vp9,mjpeg,mp1,mp2,mp3,mp3float,mp4als,mpeg1video,mpeg2video,mpeg4,msmpeg4v2,msmpeg4v3,opus,pcm_alaw,pcm_f32be,pcm_f32le,pcm_f64be,pcm_f64le,pcm_mulaw,pcm_s16be,pcm_s16le,pcm_s24be,pcm_s24le,pcm_s32be,pcm_s32le,pcm_s8,pcm_u8,prores,qtrle,rawvideo,theora,vorbis,vp6f,vp8,vp9,wmav1,wmav2,wmv1,wmv2,wmv3 \
  --enable-encoder=aac,flac,flv,gif,libmp3lame,libopenh264,libopus,libvorbis,libvpx_vp8,libvpx_vp9,mp2,mpeg2video,mpeg4,pcm_s16le,pcm_s24be,pcm_s24le,wmav2,wmv2 \
  --enable-filter=aformat,anull,aresample,atrim,format,fps,hflip,null,palettegen,paletteuse,rotate,scale,split,transpose,trim,vflip \
  --enable-bsf=aac_adtstoasc,av1_frame_merge,extract_extradata,h264_mp4toannexb,hevc_mp4toannexb,mpeg4_unpack_bframes,vp9_superframe

make -j "${FFMPEG_BUILD_JOBS:-8}"
