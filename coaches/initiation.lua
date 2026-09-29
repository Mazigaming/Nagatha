-- coaches/initiation.lua
return {
    name = "initiation",
    priority = 25,

    on_tick = function(ctx, api)
        if not ctx.task then return end
        if ctx.category == "work" then return end
        if ctx.category_secs < ctx.grace_min * 60 then return end
        api.say("initiation", 1, { task = ctx.task.name })
    end,
}
