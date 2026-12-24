"""Blender UI and operators."""

import json
from array import array
from pathlib import Path

import bpy
from bpy.props import BoolProperty, CollectionProperty, EnumProperty, FloatProperty, IntProperty, PointerProperty, StringProperty
from bpy.types import Operator, Panel, PropertyGroup, UIList

from .blender_scene import build_collection_contract, collection_roles, inspect_collection, settings_palette
from .contract import ASCII_RAMPS, unknown_roles
from .native import load_native
from .sprite import assemble_sprite_sheet, encode_png, sheet_details, sidecar_json


def _get_collection(context):
    return context.scene.voxelsplat_settings.collection


def _contract(context):
    settings = context.scene.voxelsplat_settings
    collection = _get_collection(context)
    if collection is None:
        return None, ["Choose an export collection"], []
    return build_collection_contract(collection, settings, context.scene, context.view_layer)


def _validated_json(context):
    contract, errors, warnings = _contract(context)
    if errors:
        raise ValueError("; ".join(errors))
    native = load_native()
    payload = json.dumps(contract, allow_nan=False, separators=(",", ":"))
    native.validate(payload)
    return native, payload, warnings


class VoxelSplatPaletteEntry(PropertyGroup):
    role: StringProperty(name="Role", description="Role name, as set in voxelsplat_role")
    # COLOR_GAMMA stores display (sRGB) values, which map directly to the 8-bit output.
    color: bpy.props.FloatVectorProperty(
        name="Colour", subtype="COLOR_GAMMA", size=3, min=0.0, max=1.0, default=(0.5, 0.5, 0.5))


class VoxelSplatSettings(PropertyGroup):
    collection: PointerProperty(name="Export Collection", type=bpy.types.Collection)
    grid_origin: bpy.props.FloatVectorProperty(name="Grid Origin", size=3, default=(0.0, 0.0, 0.0))
    voxel_size: FloatProperty(name="Voxel Size", default=0.25, min=0.000001, precision=5)
    seed: IntProperty(name="Seed", default=0, min=0)
    topology_mode: EnumProperty(name="Topology", items=[
        ("surface", "Surface", "Allow open geometry"),
        ("solid_required", "Solid Required", "Require unambiguous solid geometry"),
        ("solid_fallback", "Solid Fallback", "Fall back to surface occupancy when ambiguous"),
    ], default="solid_fallback")
    camera_kind: EnumProperty(name="Camera", items=[
        ("iso", "Isometric", "Isometric camera"),
        ("side", "Side", "Side view"),
        ("front", "Front", "Front view"),
        ("top", "Top", "Top view"),
    ], default="iso")
    rotation_steps: IntProperty(name="Rotation Steps", default=0, min=0, max=255)
    splat_px: IntProperty(name="Splat Pixels", default=2, min=1, max=64)
    outline: BoolProperty(name="Outline", default=True)
    outline_px: IntProperty(
        name="Outline Pixels", default=0, min=0, max=64,
        description="How far the outline reaches past each splat, in pixels; 0 matches the splat "
                    "size, and fewer pixels than a splat give a thin outline")
    use_lights: BoolProperty(
        name="Scene Lights", default=False,
        description="Shade splats from the scene's visible lights instead of the fixed top, left and "
                    "right face shades")
    light_ambient: FloatProperty(
        name="Ambient", default=0.15, min=0.0, max=16.0,
        description="Light every face gets, even facing away from all lights")
    light_steps: IntProperty(
        name="Light Steps", default=0, min=0, max=64,
        description="Round the light into this many bands per unit for a stylised look; 0 keeps it smooth")
    ascii: BoolProperty(
        name="ASCII", default=False,
        description="Redraw the ink as characters, one per square cell, picked by brightness")
    ascii_cell_splats: IntProperty(
        name="Character Size", default=4, min=1, max=64,
        description="Side of one character's square cell, in splats; 1 is one character per splat")
    ascii_ramp: EnumProperty(
        name="Characters",
        items=[(key, label, chars) for key, label, chars in ASCII_RAMPS]
        + [("custom", "Custom", "Type your own ramp, darkest first")],
        default="ascii")
    ascii_custom: StringProperty(
        name="Custom Ramp", default=" .:-=+*#%@",
        description="Characters darkest first; printable ASCII, Latin-1, box drawing, blocks and braille")
    ascii_background: BoolProperty(
        name="Background", default=False,
        description="Fill each cell behind its character with a darker shade of its colour; "
                    "otherwise the gaps between strokes are transparent")
    ascii_background_shade: FloatProperty(
        name="Background Shade", default=0.35, min=0.0, max=1.0,
        description="Brightness of the background relative to the character colour")
    ascii_dither: BoolProperty(
        name="Dither", default=False, description="Ordered dithering to smooth bands of one character")
    normal_space: EnumProperty(name="Normal Space", items=[
        ("world", "World", "World axes turned with the view, as before"),
        ("screen", "Screen",
         "X right, Y up, Z towards the viewer: a normal map for 2D lighting in game engines "
         "(OpenGL convention; flip green for DirectX)"),
    ], default="world")
    export_passes: BoolProperty(
        name="Export Passes", default=False,
        description="Also write normal, depth, part ID and emission images beside each exported PNG "
                    "or sprite sheet (name_normal.png and so on); a sheet's depth uses one scale for "
                    "all its frames")
    snap: EnumProperty(name="Snap", items=[
        ("nearest", "Nearest", "Round halves away from zero (the original rule)"),
        ("stable", "Stable",
         "Halves always round the same way, so moves by whole splats shift pixels exactly "
         "and rounding noise cannot flip splats; also removes the seam through the scene origin"),
    ], default="stable")
    palette: CollectionProperty(
        type=VoxelSplatPaletteEntry, name="Palette",
        description="Role colours; these override the built-in colours")
    palette_index: IntProperty(name="Palette Entry", default=0, min=0)


class VOXELSPLAT_OT_validate(Operator):
    bl_idname = "voxelsplat.validate"
    bl_label = "Validate"
    bl_description = "Validate the selected collection and scene contract"

    def execute(self, context):
        collection = _get_collection(context)
        if collection is None:
            self.report({"ERROR"}, "Choose an export collection")
            return {"CANCELLED"}
        palette, errors = settings_palette(context.scene.voxelsplat_settings)
        if not errors:
            _, errors, warnings = inspect_collection(collection, context.view_layer, palette)
        if errors:
            for message in errors:
                self.report({"ERROR"}, message)
            return {"CANCELLED"}
        contract, errors, warnings = _contract(context)
        if errors:
            for message in errors:
                self.report({"ERROR"}, message)
            return {"CANCELLED"}
        try:
            native = load_native()
            native.validate(json.dumps(contract, allow_nan=False, separators=(",", ":")))
        except Exception as exc:
            self.report({"ERROR"}, f"Native validation failed: {exc}")
            return {"CANCELLED"}
        for message in warnings:
            self.report({"WARNING"}, message)
        self.report({"INFO"}, f"Valid: {len(contract['parts'])} parts")
        return {"FINISHED"}


class _RenderOperator:
    def build_native(self, context):
        return _validated_json(context)

    def report_warnings(self, warnings):
        for warning in warnings:
            self.report({"WARNING"}, warning)


class VOXELSPLAT_OT_render_preview(_RenderOperator, Operator):
    bl_idname = "voxelsplat.render_preview"
    bl_label = "Render Preview"

    def execute(self, context):
        try:
            native, payload, warnings = self.build_native(context)
            width, height, rgba = native.render_rgba(payload)
            rgba = bytes(rgba)
            image = bpy.data.images.get("VoxelSplat Preview")
            if image is None:
                image = bpy.data.images.new("VoxelSplat Preview", width=width, height=height, alpha=True)
            elif tuple(image.size) != (width, height):
                image.scale(width, height)
            # The pixels are sRGB, which new images are by default and the Image Editor
            # shows unchanged. Previews saved by early builds are Non-Color, which looks
            # washed out. Changing it reloads a generated image and discards its pixels,
            # so it must come first.
            if image.colorspace_settings.name == "Non-Color":
                image.colorspace_settings.name = "sRGB"
            row_stride = width * 4
            bottom_up = b"".join(rgba[row * row_stride:(row + 1) * row_stride] for row in reversed(range(height)))
            pixels = array("f", (value / 255.0 for value in bottom_up))
            image.pixels.foreach_set(pixels)
            image.update()
            context.scene.voxelsplat_preview_image = image
            self.report_warnings(warnings)
            self.report({"INFO"}, f"Rendered {width} x {height}")
            return {"FINISHED"}
        except Exception as exc:
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}


class VOXELSPLAT_OT_export_png(_RenderOperator, Operator):
    bl_idname = "voxelsplat.export_png"
    bl_label = "Export PNG"
    filepath: StringProperty(subtype="FILE_PATH")

    def execute(self, context):
        try:
            native, payload, warnings = self.build_native(context)
            png = native.render_png(payload, scale=1)
            path = Path(bpy.path.abspath(self.filepath))
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(bytes(png))
            if context.scene.voxelsplat_settings.export_passes:
                passes = native.render_passes(payload)
                for name, suffix in PASS_FILES:
                    width, height, rgba, _ = passes[name]
                    _pass_path(path, suffix).write_bytes(encode_png(width, height, rgba))
            self.report_warnings(warnings)
            self.report({"INFO"}, f"Exported {path}")
            return {"FINISHED"}
        except Exception as exc:
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}

    def invoke(self, context, event):
        if not self.filepath:
            self.filepath = "VoxelSplat.png"
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}


# (pass name from the native renderer, file name suffix), as the command-line tool names them.
PASS_FILES = (("normal", "normal"), ("depth", "depth"), ("part_id", "id"), ("emission", "emission"))


def _pass_path(output, suffix):
    return output.with_name(f"{output.stem}_{suffix}.png")


def _frame_payload(context, frame_number):
    """Scene JSON of one frame; returns (payload, warnings)."""
    context.scene.frame_set(frame_number)
    context.view_layer.update()
    contract, errors, warnings = _contract(context)
    if errors:
        raise ValueError(f"Frame {frame_number}: {'; '.join(errors)}")
    return json.dumps(contract, allow_nan=False, separators=(",", ":")), warnings


def _render_frame(context, native, frame_number):
    """Renders one scene frame; returns ((width, height, rgba, origin), warnings)."""
    payload, warnings = _frame_payload(context, frame_number)
    width, height, rgba, origin = native.render_frame(payload)
    return (int(width), int(height), bytes(rgba), origin), warnings


def _depth_union(ranges):
    """The smallest (far, near) covering every frame's range; None when no frame draws."""
    found = [r for r in ranges if r is not None]
    if not found:
        return None
    return min(r[0] for r in found), max(r[1] for r in found)


def _write_sheet(context, frames, output, pass_frames=None):
    scene = context.scene
    settings = scene.voxelsplat_settings
    fps = scene.render.fps / scene.render.fps_base
    grid = {"origin": list(settings.grid_origin), "voxel_size": settings.voxel_size,
            "seed": settings.seed, "topology_mode": settings.topology_mode}
    png, sidecar = assemble_sprite_sheet(frames, grid, fps)
    output = Path(bpy.path.abspath(output))
    camera = {"kind": settings.camera_kind, "rotation_steps": settings.rotation_steps}
    sidecar.update(sheet_details(output.stem, len(frames), fps, camera,
                                 PASS_FILES if pass_frames else (), settings.normal_space))
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_bytes(png)
    output.with_suffix(".json").write_text(sidecar_json(sidecar), encoding="utf-8")
    # Every pass of a frame has the colour frame's size and origin, so the sheets line up
    # and share the colour sheet's sidecar.
    for name, suffix in PASS_FILES if pass_frames else ():
        png, _ = assemble_sprite_sheet([passes[name] for passes in pass_frames], grid, fps)
        _pass_path(output, suffix).write_bytes(png)
    return output


class VOXELSPLAT_OT_export_sprite_sheet(Operator):
    """Choose a file, then export the scene frame range as a sprite sheet"""
    bl_idname = "voxelsplat.export_sprite_sheet"
    bl_label = "Export Sprite Sheet"
    filepath: StringProperty(subtype="FILE_PATH")
    filter_glob: StringProperty(default="*.png", options={"HIDDEN"})

    def execute(self, context):
        if context.window is None:
            return bpy.ops.voxelsplat.export_sprite_sheet_run("EXEC_DEFAULT", filepath=self.filepath)
        return bpy.ops.voxelsplat.export_sprite_sheet_run("INVOKE_DEFAULT", filepath=self.filepath)

    def invoke(self, context, event):
        if not self.filepath:
            self.filepath = "VoxelSplat-SpriteSheet.png"
        context.window_manager.fileselect_add(self)
        return {"RUNNING_MODAL"}


class VOXELSPLAT_OT_export_sprite_sheet_run(Operator):
    """Renders every frame with a progress bar; press Esc to cancel"""
    bl_idname = "voxelsplat.export_sprite_sheet_run"
    bl_label = "Export Sprite Sheet"
    bl_options = {"INTERNAL"}
    filepath: StringProperty(subtype="FILE_PATH")

    _timer = None

    def _begin(self, context):
        scene = context.scene
        self.original_frame = scene.frame_current
        self.numbers = list(range(scene.frame_start, scene.frame_end + 1))
        self.native = load_native()
        self.frames = []
        self.warnings = []
        self.done = False
        # With passes, every frame's scene and depth range is gathered first, so all
        # frames can then be rendered on one depth scale.
        self.passes = scene.voxelsplat_settings.export_passes
        self.payloads = []
        self.ranges = []
        self.pass_frames = []

    def _step(self, context):
        if not self.passes:
            frame, warnings = _render_frame(context, self.native, self.numbers[len(self.frames)])
            self.frames.append(frame)
            self.warnings.extend(warnings)
        elif len(self.payloads) < len(self.numbers):
            payload, warnings = _frame_payload(context, self.numbers[len(self.payloads)])
            self.payloads.append(payload)
            self.ranges.append(self.native.depth_range(payload))
            self.warnings.extend(warnings)
        else:
            passes = self.native.render_passes(self.payloads[len(self.frames)], _depth_union(self.ranges))
            self.frames.append(passes["color"])
            self.pass_frames.append(passes)

    def _progress(self):
        """(steps done, total steps)."""
        if not self.passes:
            return len(self.frames), len(self.numbers)
        return len(self.payloads) + len(self.frames), 2 * len(self.numbers)

    def _end(self, context):
        wm = context.window_manager
        if self._timer is not None:
            wm.event_timer_remove(self._timer)
            self._timer = None
        wm.progress_end()
        context.workspace.status_text_set(None)
        context.scene.frame_set(self.original_frame)
        context.view_layer.update()

    def _finish(self, context):
        try:
            output = _write_sheet(context, self.frames, self.filepath, self.pass_frames)
        finally:
            self._end(context)
        for message in dict.fromkeys(self.warnings):
            self.report({"WARNING"}, message)
        self.report({"INFO"}, f"Exported {len(self.frames)} frames to {output}")
        return {"FINISHED"}

    def _fail(self, context, exc):
        self._end(context)
        self.report({"ERROR"}, str(exc))
        return {"CANCELLED"}

    def execute(self, context):
        # Blocking path for background mode and scripts.
        try:
            self._begin(context)
            while len(self.frames) < len(self.numbers):
                self._step(context)
            return self._finish(context)
        except Exception as exc:
            return self._fail(context, exc)

    def invoke(self, context, event):
        try:
            self._begin(context)
        except Exception as exc:
            self.report({"ERROR"}, str(exc))
            return {"CANCELLED"}
        wm = context.window_manager
        wm.progress_begin(0, self._progress()[1])
        self._timer = wm.event_timer_add(0.01, window=context.window)
        wm.modal_handler_add(self)
        self._status(context)
        return {"RUNNING_MODAL"}

    def _status(self, context):
        context.window_manager.progress_update(self._progress()[0])
        total = len(self.numbers)
        if self.passes and len(self.payloads) < total:
            doing = f"preparing frame {len(self.payloads) + 1} of {total}"
        else:
            doing = f"rendering frame {min(len(self.frames) + 1, total)} of {total}"
        context.workspace.status_text_set(f"VoxelSplat: {doing}  (Esc to cancel)")
        if context.area:
            context.area.tag_redraw()

    def modal(self, context, event):
        if event.type == "ESC":
            self._end(context)
            self.report({"WARNING"}, "Sprite sheet export cancelled")
            return {"CANCELLED"}
        if event.type != "TIMER":
            return {"RUNNING_MODAL"}
        try:
            self._step(context)
            self._status(context)
            if len(self.frames) == len(self.numbers):
                return self._finish(context)
        except Exception as exc:
            return self._fail(context, exc)
        return {"RUNNING_MODAL"}


class VOXELSPLAT_UL_palette(UIList):
    def draw_item(self, context, layout, data, item, icon, active_data, active_property, index=0):
        row = layout.row(align=True)
        row.prop(item, "role", text="", emboss=False)
        row.prop(item, "color", text="")


class VOXELSPLAT_OT_palette_add(Operator):
    bl_idname = "voxelsplat.palette_add"
    bl_label = "Add Palette Entry"
    bl_description = "Add a role colour"
    bl_options = {"REGISTER", "UNDO"}

    def execute(self, context):
        settings = context.scene.voxelsplat_settings
        settings.palette.add().role = "role"
        settings.palette_index = len(settings.palette) - 1
        return {"FINISHED"}


class VOXELSPLAT_OT_palette_remove(Operator):
    bl_idname = "voxelsplat.palette_remove"
    bl_label = "Remove Palette Entry"
    bl_description = "Remove the selected role colour"
    bl_options = {"REGISTER", "UNDO"}

    @classmethod
    def poll(cls, context):
        settings = context.scene.voxelsplat_settings
        return 0 <= settings.palette_index < len(settings.palette)

    def execute(self, context):
        settings = context.scene.voxelsplat_settings
        settings.palette.remove(settings.palette_index)
        settings.palette_index = max(0, min(settings.palette_index, len(settings.palette) - 1))
        return {"FINISHED"}


class VOXELSPLAT_OT_palette_add_missing(Operator):
    bl_idname = "voxelsplat.palette_add_missing"
    bl_label = "Add Grey Roles"
    bl_description = "Add an entry for every role in the collection that has no colour yet"
    bl_options = {"REGISTER", "UNDO"}

    def execute(self, context):
        settings = context.scene.voxelsplat_settings
        if settings.collection is None:
            self.report({"ERROR"}, "Choose an export collection")
            return {"CANCELLED"}
        known = {entry.role.strip() for entry in settings.palette}
        missing = unknown_roles(collection_roles(settings.collection, context.view_layer), dict.fromkeys(known))
        for role in missing:
            settings.palette.add().role = role
        if missing:
            settings.palette_index = len(settings.palette) - 1
        self.report({"INFO"}, f"Added {len(missing)} role(s)" if missing else "Every role has a colour")
        return {"FINISHED"}


class VOXELSPLAT_PT_panel(Panel):
    bl_label = "VoxelSplat"
    bl_idname = "VOXELSPLAT_PT_panel"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "VoxelSplat"

    def draw(self, context):
        layout = self.layout
        settings = context.scene.voxelsplat_settings
        layout.prop(settings, "collection")
        layout.prop(settings, "voxel_size")
        layout.prop(settings, "grid_origin")
        layout.prop(settings, "seed")
        layout.prop(settings, "topology_mode")
        layout.prop(settings, "camera_kind")
        layout.prop(settings, "rotation_steps")
        layout.prop(settings, "splat_px")
        layout.prop(settings, "outline")
        row = layout.row()
        row.active = settings.outline
        row.prop(settings, "outline_px")
        box = layout.box()
        box.prop(settings, "use_lights")
        column = box.column()
        column.active = settings.use_lights
        column.prop(settings, "light_ambient")
        column.prop(settings, "light_steps")
        box = layout.box()
        box.prop(settings, "ascii")
        column = box.column()
        column.active = settings.ascii
        column.prop(settings, "ascii_cell_splats")
        column.prop(settings, "ascii_ramp")
        if settings.ascii_ramp == "custom":
            column.prop(settings, "ascii_custom")
        column.prop(settings, "ascii_background")
        row = column.row()
        row.active = settings.ascii_background
        row.prop(settings, "ascii_background_shade")
        column.prop(settings, "ascii_dither")
        layout.prop(settings, "snap")
        row = layout.row(align=True)
        row.operator("voxelsplat.validate")
        row.operator("voxelsplat.render_preview")
        layout.operator("voxelsplat.export_png")
        layout.operator("voxelsplat.export_sprite_sheet")
        layout.prop(settings, "export_passes")
        row = layout.row()
        row.active = settings.export_passes
        row.prop(settings, "normal_space")
        image = getattr(context.scene, "voxelsplat_preview_image", None)
        if image:
            layout.template_ID(context.scene, "voxelsplat_preview_image", open="image.open")
            layout.label(text="Open in an Image Editor to inspect.", icon="INFO")


class VOXELSPLAT_PT_palette(Panel):
    bl_label = "Palette"
    bl_idname = "VOXELSPLAT_PT_palette"
    bl_parent_id = "VOXELSPLAT_PT_panel"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "VoxelSplat"
    bl_options = {"DEFAULT_CLOSED"}

    def draw(self, context):
        layout = self.layout
        settings = context.scene.voxelsplat_settings
        row = layout.row()
        row.template_list("VOXELSPLAT_UL_palette", "", settings, "palette", settings, "palette_index", rows=3)
        column = row.column(align=True)
        column.operator("voxelsplat.palette_add", icon="ADD", text="")
        column.operator("voxelsplat.palette_remove", icon="REMOVE", text="")
        layout.operator("voxelsplat.palette_add_missing")


CLASSES = (
    VoxelSplatPaletteEntry,
    VoxelSplatSettings,
    VOXELSPLAT_OT_validate,
    VOXELSPLAT_OT_render_preview,
    VOXELSPLAT_OT_export_png,
    VOXELSPLAT_OT_export_sprite_sheet,
    VOXELSPLAT_OT_export_sprite_sheet_run,
    VOXELSPLAT_UL_palette,
    VOXELSPLAT_OT_palette_add,
    VOXELSPLAT_OT_palette_remove,
    VOXELSPLAT_OT_palette_add_missing,
    VOXELSPLAT_PT_panel,
    VOXELSPLAT_PT_palette,
)


def register():
    for cls in CLASSES:
        bpy.utils.register_class(cls)
    bpy.types.Scene.voxelsplat_settings = PointerProperty(type=VoxelSplatSettings)
    bpy.types.Scene.voxelsplat_preview_image = PointerProperty(type=bpy.types.Image)


def unregister():
    if hasattr(bpy.types.Scene, "voxelsplat_preview_image"):
        del bpy.types.Scene.voxelsplat_preview_image
    if hasattr(bpy.types.Scene, "voxelsplat_settings"):
        del bpy.types.Scene.voxelsplat_settings
    for cls in reversed(CLASSES):
        bpy.utils.unregister_class(cls)
