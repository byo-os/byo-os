# Faces

`byo-faces` finds faces in pictures, and says whether two are of the same person. [`byo-lock`](../../services/lock/LOCK.md#face-recognition) uses
it. It runs on the processor, without a network, and keeps nothing.

```rust
let models = Models::load(&folder)?;
let picture = Picture::new(rgb, (width, height)).unwrap();
for face in models.find(&picture)? {
    let print = models.print(&picture, &face)?;
    let is_them = known.likeness(&print) >= SAME && models.realness(&picture, &face)? >= REAL;
}
```

## The models

They are a download of their own, about 42 MB, in [`face-models.toml`](../../services/components/list/face-models.toml).

| File | What it is | Size | License |
|------|------------|------|---------|
| `find.onnx` | [YuNet](https://github.com/opencv/opencv_zoo/tree/main/models/face_detection_yunet) finds faces, and the eyes, nose and mouth in them | 0.2 MB | MIT |
| `know.onnx` | [SFace](https://github.com/opencv/opencv_zoo/tree/main/models/face_recognition_sface) makes 128 numbers of a face, which are similar for the same person | 39 MB | Apache 2.0 |
| `real-near.onnx`, `real-far.onnx` | [MiniFASNet](https://github.com/yakhyo/face-anti-spoofing) says whether it is a person or a picture of one | 1.7 MB each | Apache 2.0 |

[`rten`](https://github.com/robertknight/rten) runs them. It is written in Rust, and adds about a dozen small crates, while ONNX Runtime and OpenCV are large
libraries in C++ that would have to be there on each computer. The results are the same as theirs, except for rounding. One picture takes about 130 ms on one
core of an ordinary computer.

## How sure it is

- `SAME` is 0.5. The makers of SFace recommend 0.363, which is meant for sorting photos. In our tests, pictures of the same person had 0.59 or more, and those
  of different people 0.13 or less. These were only a few people, and relatives can be much more similar.
- `REAL` is 0.8. Good photos of real people are sometimes below that, so look at several pictures of a camera, and take two in a row that are fine.
- An ordinary camera sees no depth. MiniFASNet finds most photos and screens that someone holds in front of it, but not all.

The numbers of a face are no picture, but others have made pictures from such numbers that look similar. So treat them as private.

## Tests

The models and pictures of people aren't in this repository. With both, the tests also compare those:

```sh
BYO_FACE_MODELS=~/.local/share/byo/face-models BYO_FACES=~/faces cargo test -p byo-faces --release
```

The pictures are called `<person>-<number>`, or `fake-<number>` if they are pictures of pictures. Nothing looks at their EXIF data, so they have to be upright.
