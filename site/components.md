# Component examples

Try an interactive card or [browse all 50 components](https://whit3rabbit.github.io/genui/library.html). Each example runs through WebAssembly in your browser. Change a control, inspect the JSON, or copy the OpenUI source into your host.

## Weather card

Combine a `Card`, rows and icons. The temperature selector writes to `$unit`. Both the current reading and the five-day forecast read that value.

<!-- demo:weather -->

## Bar chart

Switch between running and walking. `@Each` collects one distance per day and `@Sum` totals those numbers. The chart uses the same series as the total.

<!-- demo:chart -->

## Pricing slider

Bind a slider to `$seats`. The host writes a number from 1 to 20 and calls `finish` again to update the price.

<!-- demo:slider -->

## Checklist

Each checkbox keeps its own boolean value. The caption adds up the checked items, so the progress stays in sync.

<!-- demo:checklist -->

## Button actions

The buttons use `@Set` to update `$n`. The host passes the button's action pointer to `dispatch` and renders the updated stream. Remove is disabled at one guest.

<!-- demo:counter -->

## Use these in your app

Load the [full spec](https://whit3rabbit.github.io/genui/libraries/intelligent-ui.json) in place of the quickstart's `library.json`. Implement the component types in the chosen example using your own views. The [component library](https://whit3rabbit.github.io/genui/library.html) lists the signatures. The [TypeScript renderer](https://whit3rabbit.github.io/genui/typescript.html#7-drawing-the-tree-react) and [SwiftUI renderer](https://whit3rabbit.github.io/genui/swift.html#4-a-swiftui-renderer) show how to map a tree to views.
