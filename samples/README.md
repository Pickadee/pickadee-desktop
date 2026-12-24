# Samples

This folder holds the photos Pickadee's suggestions are tested against. Each photo's label is in its file name, and there is no other list to keep in sync. You can add photos at any time; the next evaluation run picks them up.

The photos are personal and large, so git ignores everything here except this README.

## File names

```
<verdict>__<original>.<ext>
<verdict>__<reasons>__<original>.<ext>
```

| Verdict | Meaning |
|---|---|
| `best` | Your favourite frame of a burst. It also counts as a keep. |
| `keep` | A keeper. |
| `reject` | Not kept. Needs at least one reason. |

Join several reasons with `+`, for example `soft-eye+overexposed`.

| Reason | Meaning |
|---|---|
| `soft` | The whole frame is soft: motion blur or camera shake |
| `missed-focus` | Focus landed off the subject |
| `soft-eye` | The body is sharp but the eye is soft |
| `eye-hidden` | The eye can't be seen, for example because the head is turned away |
| `eye-closed` | The eye is closed or covered by the nictitating membrane |
| `cut-off` | The frame edge cuts off part of the subject (wing, tail, beak) |
| `no-subject` | There is no animal in the frame |
| `obstructed` | Branches, grass or other things block the subject |
| `overexposed` / `underexposed` | The exposure is wrong |
| `not-picked` | Technically fine, but a frame from the same burst was better (pose, moment) |

Examples:

```
best__DSC03743.ARW
keep__DSC03062.ARW
keep__DSC03062.xmp                     an XMP sidecar has the same name as its photo
reject__missed-focus__DSC05120.ARW
reject__soft-eye+overexposed__DSC07711.ARW
reject__not-picked__DSC03745.ARW
```

Rules:

- **Keep the camera's original name at the end** (`DSC03743`). Bursts are found the way Pickadee found them: consecutive frame numbers, at most 2 s apart, same focal length.
- **Use camera originals only.** Leave out processed files such as DxO DeepPRIME DNGs or exports. They are denoised and sharpened, and the engine judges what comes off the card.
