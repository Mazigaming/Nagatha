-- coaches/distraction.lua
return {
    name = "distraction",
    priority = 20,

    on_tick = function(ctx, api)
        if ctx.category ~= "distraction" then return end
        local lvl = api.level_for(ctx.category_secs)
        if lvl > (ctx.state.last_level or 0) then
            ctx.state.last_level = lvl
            api.say("distraction", lvl, { app = ctx.app, mins = math.floor(ctx.category_secs / 60) })
        end
    end,

    on_event = function(ev, ctx, api)
        if ev == "category_changed" and ev.to == "work" and ctx.state.last_level then
            api.praise("back_to_work")
            ctx.state.last_level = 0
        end
    end,
}
