# Media fixture

`media-av.mp4` contains one second of a generated 64×48 test pattern and synthesized 500 Hz tone. It contains no third-party footage or recording. It was generated using a developer FFmpeg build with `lavfi` enabled.

```sh
ffmpeg -f lavfi -i 'testsrc2=s=64x48:r=25:d=1' -f lavfi -i 'sine=frequency=500:duration=1' -c:v mpeg4 -c:a aac media-av.mp4
```
