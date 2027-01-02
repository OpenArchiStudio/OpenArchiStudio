# Opening surrounds

What goes round a door's or a window's opening in a wall of layers: the layers that turn into its jambs and
under its head, the lintel over it and the sills under it. Archicad turns a composite's skins at the jambs from the door's or the window's settings (Wall Closure); the lintel is ours.

- **The surround** is a named entry of the project, `types.opening_surround`, made by `type {category: "opening surround"}`: `outside`
  and `inside` say how many layers turn from that face in, how thick each is in the return (none: as in the wall) and how far in they
  go (none: as far as the frame); `lintel` its material, height, bearing past the masonry's hole each side and depth from the core's
  inner face. The core, from the first Structure layer on, never turns. A new project has none, and nothing changes until one is given.
- **Who has it.** `opening_surround` gives it to a type of doors or windows, the project's or an object's variant
  (`types.surround_of`, which goes with the type when that is deleted). A door's or a window's own `surround` wins: a name, `""` for
  none, left out its type's (`surround::name_of`).
- **The geometry.** The opening keeps its size and the wall's body its shape: what changes is which layer each part belongs to. The
  core steps back by the returns, so the masonry's hole is the larger. `surround::around` gives upright boxes along the wall, and
  `walls::run_on` carves them out of the wall's layers after the joins, at every height. Plans, sections, the 3D view and a section
  box's faces read only that. A lintel's layer is numbered after the type's own: read layers with `surround::layers`, not
  `Model::type_layers`, wherever a place comes from `run_on`. A turned layer's pattern runs across the wall (`Skins::turned`), and shows
  at every scale the layer's own does, however thin it is there.
- **The head.** With `head` the layers go round the top as round the jambs, each layer's corner whole. A lintel is then whole and
  level on the thicker of the returns, which go over the whole frame (with a subframe, up to it); on the other side, the inside as a rule, the opening goes up
  to the lintel from behind the frame, its own returns under it and down the back of the frame (`surround::turning`).
- **The reveal.** `inner_reveal` widens the opening inside, each side by `widen` at the interior face: `splayed`, little by little
  from the frame, or `straight`, at once behind it. The inside's layers follow it, and the inner sill is as wide. One that would
  pass the wall's end is left out. A widening changes the net wall volume even when no layer turns. Above a sloping inner
  sill the recess follows the reveal, leaving the ends of the board embedded in the wall.
- **What is open** of the wall, where it isn't the hole alone, is `surround::voids`, which plans read in place of
  `Model::opening_voids`.
- **The sills**, `outer_sill` and `inner_sill`, are solids of the door or the window (`surround::sills`), the outer from the
  middle of the frame out and the inner from its inner side in, so neither goes through the wall. Between them, under the frame,
  is the innermost of the layers that turn from outside, the insulation as a rule. Each has a material, a thickness, an overhang
  past the wall's face, sides into the jambs and slope, which starts past the frame. Their top is the opening's bottom by the
  frame, in either way of giving the size. The wall is cut where they stand (`surround::cuts`, which every wall body reads in
  place of `Model::opening_voids`), so its volume is the less. A plan shows their edges past the wall, whose face they cover,
  and a section their material.
- **A window's own sill board**, such as the library windows' `Sill Board`, needs no surround. Any flat box of a door's or a
  window's object that lies under the opening and goes past one face of the wall is one (`surround::own_boards`). The wall is cut
  where it stands, so it is seen as far as the frame. With a `frame_offset` the end by the frame moves and the edge keeps its
  distance from the wall's face (`surround::board_edges`). At a widened inner reveal the board reaches both finished jambs
  and keeps its set extension past each. A board facing outside keeps its original width. Where the surround has a sill
  on that side, the object's board isn't built and the surround's takes its place (`surround::sill_from`): there is one sill a side,
  and the window's settings say so. Curved and slanted walls and curtain walls aren't cut. For a straight, upright layered wall
  with rectangular openings and no attachments or solid operations, IFC and material takeoff include the recess even when
  the project has no surrounds. The board itself belongs to the opening.
- **The size.** As it starts, the size of the door or the window is the opening's, and the masonry's hole is the larger. With
  `fixed_hole` it is the hole's, and the opening is the smaller by the returns: `Model::opening_type`, its object's forms, schedules
  and IFC all have it smaller (`Model::fitted`, which seeds the object's Width and Height), and `Model::opening_nominal` is the size
  given, which the info box shows and edits. Where nothing would be left of it, it stays as it is.
- **The frame** is found in the object's solids at a jamb, half way up (`surround::frame`), and follows `frame_offset`; an opening
  with no object has it in the wall's middle. Where layers turn from both sides, the thinner return runs on behind the frame to the
  other's, unless its depth is given.
- **The subframe.** `subframe` ({material}) is what the frame is fixed in: it stands on the masonry, as thick as the thicker of the
  returns and as deep as the frame, in the jambs, over the head and under the opening where the layers turn there. The layers of each
  side end against it or at their own face of the frame, so neither insulation nor a finish goes behind the frame. A surround made in
  the window starts with one; with none, as in projects made before it, the thinner return runs on behind the frame as above. It is
  counted with the wall, a layer numbered past the type's own as a lintel's is.
- **Where.** Straight, upright walls of layers, unframed, with no profile, cuts or curtain grid, and rectangular openings, an object's
  void included. Any other wall or opening is left as it is.
- **Edges.** Jambs are enabled unless `omit_jambs` is true. Set `head` and `sill_return` independently. With a fixed hole,
  the bottom return lifts the frame. Where a board is also fitted its recess takes precedence over the return.
- **Quantities and IFC.** For straight walls with level ends and rectangular openings, the cut layer solids supply both the
  material takeoff and styled IFC wall body. Each thickness is measured separately. Boards belong to the filling in IFC
  and count with the host in takeoff. Board area is horizontal, thickness vertical. The void remains as a reference.
- **Limits.** Sloping attachments, solid operations and mixed non-rectangular voids use ordinary wall export and quantities. Views that don't draw a wall's layers don't show it. Copied to another project, an
  opening brings its own surround, not the one its type is given.
- **The window.** Properties of a door or a window has Opening Surround (its own, By Type or None, with `…` to edit it or make one)
  and Opening Surround of Type; its Settings the first. A surround's Type Properties also open from the browser, under Objects
  (`surround_ui.rs`).

Tests: `crates/core-tests/tests/views/opening_surround_tests.rs`, `crates/ui-egui/src/tests/opening_surround.rs`.
