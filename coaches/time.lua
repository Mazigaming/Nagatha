-- coaches/time.lua
return {
    name = "time",
    priority = 15,

    on_tick = function(ctx, api)
        if ctx.category ~= "work" then return end
        if ctx.category_secs > 0 and ctx.category_secs % 1800 == 0 then
            api.say("time", 1, { mins = math.floor(ctx.category_secs / 60) })
        end
    end,
}
