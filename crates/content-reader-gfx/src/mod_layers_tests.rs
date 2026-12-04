use content_reader_layers::test_support::Stack;

#[test]
fn one_unreadable_mod_sprite_costs_only_itself_and_keys_match_without_case() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("sprites");
    let (base, addon) = (stack.base(), stack.addon());
    stack.write(
        &base,
        "interface/base.gfx",
        "spriteTypes = { spriteType = { name = GFX_idea_x texturefile = gfx/interface/base_x.dds } }",
    );
    stack.write(
        &addon,
        "interface/zz_mod.gfx",
        "spriteTypes = { \
           SpriteType = { name = GFX_idea_x TextureFile = \"gfx//interface/mod_x.tga\" NoOfFrames = 2 } \
           spriteType = { name = GFX_broken texturefile = gfx/interface/b.dds noOfFrames = -2 } \
           spriteType = { name = GFX_fine texturefile = gfx/interface/f.dds } }",
    );
    let layers = stack.layers(&[]);
    let set = crate::gfx::read(&layers).unwrap();
    let idea = set.lookup("GFX_idea_x").unwrap();
    assert_eq!(
        (idea.texture.as_deref(), idea.frames),
        (Some("gfx/interface/mod_x.tga"), 2)
    );
    assert!(set.contains("GFX_fine"));
    assert!(set.find("GFX_broken").is_err());
    assert_eq!(set.refused.len(), 1);
    assert!(set.refused[0].contains("GFX_broken"), "{:?}", set.refused);
    assert!(
        set.refusal("GFX_broken")
            .unwrap()
            .contains("noOfFrames is -2")
    );
}

#[test]
fn a_refused_sprite_override_withdraws_the_earlier_declaration() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("sprite_override");
    let (base, addon) = (stack.base(), stack.addon());
    stack.write(
        &base,
        "interface/base.gfx",
        "spriteTypes = { spriteType = { name = GFX_idea_x texturefile = gfx/interface/base_x.dds } \
         spriteType = { name = GFX_idea_y texturefile = gfx/interface/base_y.dds } }",
    );
    stack.write(
        &addon,
        "interface/zz_mod.gfx",
        "spriteTypes = { \
           spriteType = { name = GFX_idea_x texturefile = gfx/interface/mod_x.dds noOfFrames = -2 } \
           spriteType = { name = GFX_idea_y texturefile = gfx/interface/mod_y.dds noOfFrames = -2 } \
           spriteType = { name = GFX_idea_y texturefile = gfx/interface/mod_y2.dds } }",
    );
    let set = crate::gfx::read(&stack.layers(&[])).unwrap();
    let reason = set.lookup("GFX_idea_x").unwrap_err();
    assert!(
        reason.contains("zz_mod.gfx") && reason.contains("GFX_idea_x"),
        "{reason}"
    );
    assert_eq!(
        set.lookup("GFX_idea_y").unwrap().texture.as_deref(),
        Some("gfx/interface/mod_y2.dds")
    );
    assert!(set.find("GFX_none").unwrap().is_none());
}

#[test]
fn a_tree_unreadable_sprite_file_keeps_its_native_prefix_and_later_replacements() {
    content_reader_script::test_game::enter();
    let stack = Stack::new("sprite_unreadable");
    let (base, addon) = (stack.base(), stack.addon());
    stack.write(
        &base,
        "interface/base.gfx",
        "spriteTypes = { spriteType = { name = GFX_idea_x texturefile = gfx/interface/base_x.dds } \
         spriteType = { name = GFX_idea_y texturefile = gfx/interface/base_y.dds } \
         spriteType = { name = GFX_idea_z texturefile = gfx/interface/base_z.dds } }",
    );
    let broken = "spriteTypes = { spriteType = { name = GFX_idea_x texturefile = gfx/interface/mod_x.dds } \
                  spriteType = { name = \"GFX_idea_z\" texturefile = gfx/interface/mod_z.dds } } } \
                  spriteTypes = { spriteType = { name = GFX_other } }";
    assert!(content_reader_parser::parser::parse(broken.as_bytes()).is_err());
    stack.write(&addon, "interface/mod.gfx", broken);
    stack.write(
        &addon,
        "interface/zz_mod.gfx",
        "spriteTypes = { spriteType = { name = GFX_idea_z texturefile = gfx/interface/zz_z.dds } }",
    );
    let set = crate::gfx::read(&stack.layers(&[])).unwrap();
    assert_eq!(
        set.lookup("GFX_idea_x").unwrap().texture.as_deref(),
        Some("gfx/interface/mod_x.dds")
    );
    assert_eq!(
        set.lookup("GFX_idea_y").unwrap().texture.as_deref(),
        Some("gfx/interface/base_y.dds")
    );
    assert_eq!(
        set.lookup("GFX_idea_z").unwrap().texture.as_deref(),
        Some("gfx/interface/zz_z.dds")
    );
    assert!(set.find("GFX_other").unwrap().is_none());
    assert!(set.refused.is_empty(), "{:?}", set.refused);
}
