-- coaches/body.lua
return {
    name = "body",
    priority = 10,

    on_tick = function(ctx, api)
        if ctx.idle_secs > 0 then return end
        if ctx.since.water_secs >= 7200 then
            api.say("body", 2, { mins = math.floor(ctx.since.water_secs / 60) })
        elseif ctx.since.water_secs >= 3600 then
            api.say("body", 1, { mins = math.floor(ctx.since.water_secs / 60) })
        end
    end,
}
