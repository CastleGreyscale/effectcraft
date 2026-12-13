---
title: Animate text in one letter at a time
description: Use the Text Stagger panel to set where text starts, then play it in one character, word or line after another with one Progress slider.
order: 60
---

Select a text layer, open **Window ▸ Text Stagger** and click **New Stagger**. The text now fades in one character after another. Set where the text starts under **Start State**, and how fast it plays with the two **Progress** keyframes.

You need a composition with a text layer. See [Make your first composition](make-a-composition.md).

## Steps

1. Select the text layer in the Timeline.
2. Choose **Window ▸ Text Stagger**.
3. Set **Duration**: how long each character takes to arrive, in seconds. The default is 1 second.
4. Click **New Stagger**. EffectCraft adds two keyframes to **Progress**: 0 at the current time and 100 one **Duration** later. At first each character starts invisible (**Opacity** 0). To start from your own look instead, see [Defaults](#defaults).
5. Under **Start State**, open **Add Start Setting** and choose a property, for example **Position**. Set the value the text starts at, for example a **Position** of 0, 80 to rise up from below.
6. Set **Delay**: the number of frames between one character starting and the next.
7. Press the Spacebar to play it.

## How Progress works

- **Progress** 0 is the start state you set. **Progress** 100 is the text as you typed it.
- Each character, word or line plays the whole **Progress** curve, **Delay** frames after the one before it. To change the speed, move the second **Progress** keyframe in the Timeline. To change the feel, ease the keyframes as usual. See [Animate with keyframes](animate-with-keyframes.md).
- Values over 100 go past the text's normal state and back again. For example, key **Progress** to 110 and then to 100 for an overshoot.
- Values below 0 do nothing more than 0.

## Animate text out

Check **Animate Out** under **Timing** to play the animation the other way: the text starts at rest and ends at the values you set, which the panel now calls **End State**. Use one Stagger to bring text in and a second one with **Animate Out** to take it away.

1. Select the text layer and click **New Stagger** at the time the text should start to leave.
2. Check **Animate Out**.
3. Under **End State**, set where each character goes, for example **Opacity** 0 and a **Position** of 0, -80.

**Progress** still runs from 0 to 100: 0 is the text at rest and 100 is the end state. **Delay**, **Order** and **Bounce** work the same way.

## Settings

- **Based On**: what moves one at a time: **Characters**, **Characters Excluding Spaces**, **Words** or **Lines**.
- **Order**: **Forward** (first to last), **Reverse**, **From Center**, **From Edges** or **Random**. **Random** shows a **Random Seed**. Change it for a different order.
- **Bounce after each Progress keyframe**: each character springs past its place and settles. **Amplitude** sets how far it goes, **Frequency** how many bounces per second, and **Decay** how quickly they die out. The bounce takes its size from how fast **Progress** is moving into the keyframe. If the last keyframe is eased to a stop there is nothing to bounce with, and the panel says so. Make that keyframe linear.
- To take a property out of the start state, click the **✕** at the end of its row.
- **Animation ▸ Add Stagger Animation** adds a Stagger to the selected text layer without opening the panel.
- A layer can have more than one Stagger. Pick the one to change from **Stagger** at the top of the panel.
- Variable fonts: **Add Start Setting** also lists the font's variable axes, such as weight. A Stagger can start up to 4 axes. These are not saved to .aep files.

## Presets

Save a Stagger you like as a preset, then use it on other layers, comps and projects.

1. Select the layer with the Stagger and open **Window ▸ Text Stagger**.
2. Under **Save**, type a **Preset Name** and click **Save Preset**. The preset is a file in your Presets folder. The same folder appears in **Effects & Presets**.
3. To use it, select one or more text layers, pick it under **Presets ▸ Preset**, and click **Apply to Selected Layers**. Each layer gets a Stagger that starts at the current time. You can also apply the preset from **Effects & Presets** or **Animation ▸ Apply Animation Preset...**.

A Stagger made from a preset, or saved as one, follows that preset. The panel shows **Follows the preset** with its name.

### Change a preset everywhere

1. Change any Stagger that follows the preset.
2. Click **Replace Preset** under **Save**. The name is already filled in.
3. Every other Stagger that follows the preset is now out of date. The panel says how many are in the project. Click **Update All in Project**, or **Update from Preset** for one Stagger.

An update replaces the start state, the timing, the bounce and the **Progress** keyframes. Each Stagger keeps where in time it starts. **Edit ▸ Undo** undoes the whole update.

Other projects find the preset by its name in your Presets folder. When you open one, the panel shows the same count and **Update All in Project** button. To update many project files at once, run this for each file from a terminal:

```
effectcraft-cli exec text.updateStaggers --params '{"dir": "<your Presets folder>"}' --project "My Project.ecproj" --save
```

- If a preset is renamed or deleted, Staggers that follow it say it is not in the Presets folder. They keep working as they are.
- **Unlink** makes a Stagger stop following its preset.

## Defaults

Click **Set as Default** to make **New Stagger** and **Animation ▸ Add Stagger Animation** start like the current Stagger: its start state, timing, bounce and **Progress** keyframes. **Duration** then starts at the default's length; change it to stretch the **Progress** keyframes. **Reset Default** goes back to the built-in fade-in.

## What EffectCraft adds to the layer

A Stagger is made of ordinary parts, so the animation keeps working without the panel:

- a **Slider Control** effect named, for example, **Stagger 1 Progress**, holding the **Progress** keyframes;
- a text animator named **Stagger 1**, holding the start state, with one **Expression Selector** whose expression does the timing.

The timing settings are written at the top of that expression. If you edit the expression by hand, the panel can no longer read them and shows **Rebuild**. **Rebuild** writes a new expression from the panel's settings and replaces your edit.

## Next

[Render a video](render-a-video.md).
