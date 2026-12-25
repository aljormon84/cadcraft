# Parity checklist

> **Generated:** 2026-12-25 by `cargo xtask parity`. Do not edit by hand.

Menu-breadth parity: a reference menu item counts as covered when a CADCraft command is registered under the same menu label. It measures breadth, not depth; see [target-app-parity.md](target-app-parity.md) for the weighted assessment.

**Menu breadth: 383 / 491 items (78%)** · 597 registered commands.

| Menu | Items | Covered | % |
|---|---|---|---|
| File | 22 | 13 | 59% |
| Edit | 13 | 12 | 92% |
| View | 75 | 69 | 92% |
| Insert | 11 | 5 | 45% |
| Format | 27 | 27 | 100% |
| Tools | 85 | 76 | 89% |
| Draw | 87 | 82 | 94% |
| Dimension | 28 | 28 | 100% |
| Modify | 113 | 68 | 60% |
| Window | 22 | 3 | 14% |
| Help | 8 | 0 | 0% |

**Headless ([RFC-0052](https://github.com/storytold/craft-contrib/blob/main/rfcs/0052-headless-reach.md)): 383 yes, 108 no (window 27, os 6, engine-gap 75), 0 partial, 0 unknown.**

A covered item is `headless: yes`: the command that covers it is in the engine registry that `cadcraft-cli` and the MCP server load. An item not covered carries its hand mark from `HEADLESS` in `xtask/src/parity.rs`, or `unknown`.

## Not yet covered

- File > New Sheet Set...: headless: no, reach: engine-gap (sheet sets could be commands)
- File > Open Sheet Set...: headless: no, reach: engine-gap (sheet sets could be commands)
- File > Open Recent > Clear Menu: headless: no, reach: window (the desktop recent-files list)
- File > Attach...: headless: no, reach: engine-gap (attaching a reference could be a command)
- File > Export Layout to Model...: headless: no, reach: engine-gap (the export could be a command)
- File > Package Drawing...: headless: no, reach: engine-gap (packaging a drawing could be a command)
- File > DWG Compare...: headless: no, reach: engine-gap (comparing drawings could be a command)
- File > Markup Import...: headless: no, reach: engine-gap (the import could be a command)
- File > Share...: headless: no, reach: os (an online sharing service)
- Edit > Undo Group of commands: headless: no, reach: engine-gap (undo groups could be a command)
- View > Render > Light > New Point Light: headless: no, reach: engine-gap (rendering could be a command)
- View > Render > Light > New Spotlight: headless: no, reach: engine-gap (rendering could be a command)
- View > Render > Light > New Distant Light: headless: no, reach: engine-gap (rendering could be a command)
- View > Render > Light > Light Glyphs: headless: no, reach: engine-gap (rendering could be a command)
- View > Render > Materials Browser: headless: no, reach: engine-gap (rendering could be a command)
- View > Enter Full Screen: headless: no, reach: window (the desktop window)
- Insert > PDF Underlay...: headless: no, reach: engine-gap (the underlay could be inserted by a command)
- Insert > Raster Image Reference...: headless: no, reach: engine-gap (the reference could be inserted by a command)
- Insert > Field...: headless: no, reach: engine-gap (fields could be inserted by a command)
- Insert > Layout > Layout from Template...: headless: no, reach: engine-gap (layouts could be created by a command)
- Insert > ACIS File...: headless: no, reach: engine-gap (the import could be a command)
- Insert > Drawing Exchange Binary...: headless: no, reach: engine-gap (the import could be a command)
- Tools > Spelling: headless: no, reach: engine-gap (a spell check could be a command)
- Tools > Update Fields: headless: no, reach: engine-gap (updating fields could be a command)
- Tools > Edit Xref in Place: headless: no, reach: window (edits a reference in the desktop view)
- Tools > Customize > Interface (CUI)...: headless: no, reach: window (a desktop dialog)
- Tools > Import Settings: headless: no, reach: engine-gap (importing settings could be a command)
- Tools > Export Settings: headless: no, reach: engine-gap (exporting settings could be a command)
- Tools > Express Tools > Super Hatch > Image...: headless: no, reach: engine-gap (image and reference hatches could be commands)
- Tools > Express Tools > Super Hatch > Xref...: headless: no, reach: engine-gap (image and reference hatches could be commands)
- Tools > Express Tools > Super Hatch > Select Existing Object: headless: no, reach: window (picks an object in the desktop view)
- Draw > 3D Modeling > Surfaces > Planar: headless: no, reach: engine-gap (3D solid and surface creation could be commands)
- Draw > 3D Modeling > Surfaces > Network: headless: no, reach: engine-gap (3D solid and surface creation could be commands)
- Draw > 3D Modeling > Surfaces > Patch: headless: no, reach: engine-gap (3D solid and surface creation could be commands)
- Draw > 3D Modeling > Setup > Drawing: headless: no, reach: engine-gap (3D solid and surface creation could be commands)
- Draw > 3D Modeling > Setup > Profile: headless: no, reach: engine-gap (3D solid and surface creation could be commands)
- Modify > Object > External Reference > Frame: headless: no, reach: engine-gap (the frame setting could be a command)
- Modify > Object > Image > Adjust...: headless: no, reach: engine-gap (image settings could be commands)
- Modify > Object > Image > Quality: headless: no, reach: engine-gap (image settings could be commands)
- Modify > Object > Image > Frame: headless: no, reach: engine-gap (image settings could be commands)
- Modify > Solid Editing > Imprint Edges: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Fillet edges: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Chamfer edges: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Color edges: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Copy edges: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Extrude faces: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Move faces: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Offset faces: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Delete faces: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Rotate faces: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Taper faces: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Color faces: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Copy faces: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Clean: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Separate: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Shell: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Solid Editing > Check: headless: no, reach: engine-gap (solid editing could be commands)
- Modify > Surface Editing > Untrim: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Surface Editing > Sculpt: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Surface Editing > Convert to NURBS: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Surface Editing > Convert to Mesh: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Surface Editing > NURBS Surface Editing > Show CV: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Surface Editing > NURBS Surface Editing > Hide CV: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Surface Editing > NURBS Surface Editing > Add CV: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Surface Editing > NURBS Surface Editing > Remove CV: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Surface Editing > NURBS Surface Editing > Rebuild: headless: no, reach: engine-gap (surface editing could be commands)
- Modify > Mesh Editing > Smooth More: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Smooth Less: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Refine Mesh: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Crease: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Uncrease: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Split Face: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Extrude Face: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Merge Face: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Spin Triangle Face: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Close Hole: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Collapse Face or Edge: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Convert to Faceted Solid: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Convert to Faceted Surface: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Convert to Smooth Solid: headless: no, reach: engine-gap (mesh editing could be commands)
- Modify > Mesh Editing > Convert to Smooth Surface: headless: no, reach: engine-gap (mesh editing could be commands)
- Window > Minimize: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Minimize All: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Zoom: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Tool Bar: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > File Tab: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Tool Sets: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Status Bar: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Command Line: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Blocks: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Properties Inspector: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Traces: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Sheet Set Manager: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Materials Browser: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Activity Insights: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Geometry Cleanup: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Hide Palettes: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Reset Palettes: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Start: headless: no, reach: window (opens or arranges a desktop window or palette)
- Window > Drawing1.dwg: headless: no, reach: window (opens or arranges a desktop window or palette)
- Help > AutoCAD Help: headless: no, reach: os (opens online help in the browser)
- Help > Autodesk Assistant: headless: no, reach: os (an online assistant service)
- Help > Download Offline Help: headless: no, reach: os (an online download)
- Help > What's New: headless: no, reach: os (opens online help in the browser)
- Help > Highlight New Features: headless: no, reach: window (a desktop help window or dialog)
- Help > Recover Files: headless: no, reach: window (a desktop help window or dialog)
- Help > Send Feedback: headless: no, reach: os (an online feedback service)
- Help > Privacy Settings...: headless: no, reach: window (a desktop help window or dialog)
