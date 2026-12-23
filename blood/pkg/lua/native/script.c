// Lua 5.1 as one source file, and the only way into it. Lua leaves an error by `longjmp`. Every function Blood calls
// therefore does its work inside `lua_pcall`, and nothing here calls back into Blood.
//
// State, errors and tracebacks are set up as the Rust app's library mlua 0.12.3 does it, because people read the texts.

#define LUA_CORE
#define LUA_LIB
#define luaall_c

#ifdef _WIN32
#define _CRT_SECURE_NO_WARNINGS
#else
#define LUA_USE_ULONGJMP
#endif

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Weverything"
#include "lua/src/lapi.c"
#include "lua/src/lcode.c"
#include "lua/src/ldebug.c"
#include "lua/src/ldo.c"
#include "lua/src/ldump.c"
#include "lua/src/lfunc.c"
#include "lua/src/lgc.c"
#include "lua/src/llex.c"
#include "lua/src/lmem.c"
#include "lua/src/lobject.c"
#include "lua/src/lopcodes.c"
#include "lua/src/lparser.c"
#include "lua/src/lstate.c"
#include "lua/src/lstring.c"
#include "lua/src/ltable.c"
#include "lua/src/ltm.c"
#include "lua/src/lundump.c"
#include "lua/src/lvm.c"
#include "lua/src/lzio.c"
#include "lua/src/lauxlib.c"
#include "lua/src/lbaselib.c"
#include "lua/src/lmathlib.c"
#include "lua/src/lstrlib.c"
#include "lua/src/ltablib.c"
#pragma clang diagnostic pop

#include <stdint.h>

// What mlua keeps of its own inside Lua. With as much held here, `collectgarbage("count")` and the memory limit agree.
#define HELD_BY_MLUA 4048

#define SPENT "define script exceeded its instruction limit"

// What `bp_lua_*` functions answer. A text or bytes wait in `result` then.
enum { DONE, RUNTIME_ERROR, SYNTAX_ERROR, MEMORY_ERROR };

typedef struct {
    lua_State *lua;
    size_t used;
    size_t limit;
    int limit_is_off;
    uint32_t steps;
    uint32_t most_steps;
    int is_spent;
    unsigned char *result;
    size_t result_len;
    size_t result_room;
    int result_failed;
} Script;

static const char SPENT_ERROR = 0;

static void *allocate(void *data, void *block, size_t old, size_t size) {
    Script *s = data;
    if (size == 0) {
        if (block) s->used -= old;
        free(block);
        return NULL;
    }
    size_t before = block ? old : 0;
    if (size > before && s->used + (size - before) > s->limit && !s->limit_is_off) return NULL;
    void *moved = realloc(block, size);
    if (moved) s->used += size - before;
    return moved;
}

static Script *script_of(lua_State *L) {
    void *data;
    lua_getallocf(L, &data);
    return data;
}

static void put(Script *s, const void *bytes, size_t len) {
    if (s->result_failed) return;
    if (s->result_len + len > s->result_room) {
        size_t room = (s->result_len + len) * 2 + 256;
        unsigned char *moved = realloc(s->result, room);
        if (!moved) {
            s->result_failed = 1;
            return;
        }
        s->result = moved;
        s->result_room = room;
    }
    if (len) memcpy(s->result + s->result_len, bytes, len);
    s->result_len += len;
}

static void put_byte(Script *s, unsigned char byte) { put(s, &byte, 1); }
static void put_u32(Script *s, uint32_t number) { put(s, &number, 4); }

// ---- Error texts ----

static int is_spent_error(lua_State *L, int at) {
    lua_pushvalue(L, at);
    lua_pushlightuserdata(L, (void *)&SPENT_ERROR);
    lua_rawget(L, LUA_REGISTRYINDEX);
    int same = lua_rawequal(L, -1, -2);
    lua_pop(L, 2);
    return same;
}

static int count_levels(lua_State *L) {
    lua_Debug ar;
    int low = 1, high = 1;
    while (lua_getstack(L, high, &ar)) {
        low = high;
        high *= 2;
    }
    while (low < high) {
        int middle = (low + high) / 2;
        if (lua_getstack(L, middle, &ar)) low = middle + 1;
        else high = middle;
    }
    return high - 1;
}

// Looks for the value at `object` in the table on top, down to `depth` tables, and leaves its name.
static int find_field(lua_State *L, int object, int depth) {
    if (depth == 0 || !lua_istable(L, -1)) return 0;
    lua_pushnil(L);
    while (lua_next(L, -2)) {
        if (lua_type(L, -2) == LUA_TSTRING) {
            if (lua_rawequal(L, object, -1)) {
                lua_pop(L, 1);
                return 1;
            }
            if (find_field(L, object, depth - 1)) {
                lua_pushliteral(L, ".");
                lua_replace(L, -3);
                lua_concat(L, 3);
                return 1;
            }
        }
        lua_pop(L, 1);
    }
    return 0;
}

static int push_global_name(lua_State *L, lua_Debug *ar) {
    int top = lua_gettop(L);
    lua_getinfo(L, "f", ar);
    lua_pushvalue(L, LUA_GLOBALSINDEX);
    luaL_checkstack(L, 6, "not enough stack");
    if (!find_field(L, top + 1, 2)) {
        lua_settop(L, top);
        return 0;
    }
    const char *name = lua_tostring(L, -1);
    if (strncmp(name, "_G.", 3) == 0) {
        lua_pushstring(L, name + 3);
        lua_remove(L, -2);
    }
    lua_pushvalue(L, -1);
    lua_replace(L, top + 1);
    lua_settop(L, top + 1);
    return 1;
}

static void push_function_name(lua_State *L, lua_Debug *ar) {
    if (push_global_name(L, ar)) {
        lua_pushfstring(L, "function '%s'", lua_tostring(L, -1));
        lua_remove(L, -2);
    } else if (*ar->namewhat) {
        lua_pushfstring(L, "%s '%s'", ar->namewhat, ar->name);
    } else if (*ar->what == 'm') {
        lua_pushliteral(L, "main chunk");
    } else if (*ar->what != 'C') {
        lua_pushfstring(L, "function <%s:%d>", ar->short_src, ar->linedefined);
    } else {
        lua_pushliteral(L, "?");
    }
}

// `luaL_traceback` of later versions, from the level of the caller on.
static void push_traceback(lua_State *L, const char *message) {
    enum { FIRST = 10, LAST = 11 };
    lua_Debug ar;
    int top = lua_gettop(L), level = 0, levels = count_levels(L);
    int left = levels - level > FIRST + LAST ? FIRST : -1;
    lua_pushfstring(L, "%s\n", message);
    lua_pushliteral(L, "stack traceback:");
    while (lua_getstack(L, level, &ar)) {
        if (left == 0) {
            int skipped = levels - level - LAST;
            lua_pushfstring(L, "\n\t...\t(skipping %d levels)", skipped + 1);
            level += skipped;
        } else {
            lua_getinfo(L, "Sln", &ar);
            if (*ar.what == 't') {
                lua_pushliteral(L, "\n\t(...tail calls...)");
            } else {
                if (ar.currentline <= 0) lua_pushfstring(L, "\n\t%s: in ", ar.short_src);
                else lua_pushfstring(L, "\n\t%s:%d: in ", ar.short_src, ar.currentline);
                push_function_name(L, &ar);
                lua_concat(L, lua_gettop(L) - top);
            }
        }
        level += 1;
        left -= 1;
    }
    lua_concat(L, lua_gettop(L) - top);
}

// `luaL_tolstring` of later versions.
static const char *push_text(lua_State *L, int at) {
    if (luaL_callmeta(L, at, "__tostring")) {
        if (!lua_isstring(L, -1)) luaL_error(L, "'__tostring' must return a string");
        return lua_tostring(L, -1);
    }
    switch (lua_type(L, at)) {
    case LUA_TNIL: lua_pushliteral(L, "nil"); break;
    case LUA_TSTRING:
    case LUA_TNUMBER: lua_pushvalue(L, at); break;
    case LUA_TBOOLEAN: lua_pushstring(L, lua_toboolean(L, at) ? "true" : "false"); break;
    default: {
        int has_name = luaL_getmetafield(L, at, "__name");
        const char *name = has_name && lua_type(L, -1) == LUA_TSTRING ? lua_tostring(L, -1) : luaL_typename(L, at);
        lua_pushfstring(L, "%s: %p", name, lua_topointer(L, at));
        if (has_name) lua_replace(L, -2);
    }
    }
    return lua_tostring(L, -1);
}

static int handle_error(lua_State *L) {
    if (!lua_checkstack(L, 2) || is_spent_error(L, 1)) return 1;
    const char *text = push_text(L, 1);
    if (lua_checkstack(L, 11)) {
        push_traceback(L, text);
        lua_remove(L, -2);
    }
    return 1;
}

// Takes the error off the stack and leaves its text in `result`.
static int told(Script *s, int status) {
    lua_State *L = s->lua;
    size_t len = sizeof SPENT - 1;
    const char *text = SPENT;
    s->result_len = 0;
    if (lua_type(L, -1) == LUA_TSTRING) text = lua_tolstring(L, -1, &len);
    put(s, text, len);
    lua_settop(L, 0);
    return status == LUA_ERRSYNTAX ? SYNTAX_ERROR : status == LUA_ERRMEM ? MEMORY_ERROR : RUNTIME_ERROR;
}

// Calls `work` with `data`. An error comes back with a traceback.
static int guarded(Script *s, lua_CFunction work, void *data) {
    lua_State *L = s->lua;
    s->limit_is_off += 1;
    lua_pushcfunction(L, handle_error);
    lua_pushcfunction(L, work);
    s->limit_is_off -= 1;
    lua_pushlightuserdata(L, data);
    int status = lua_pcall(L, 1, LUA_MULTRET, 1);
    return status ? told(s, status) : DONE;
}

// ---- Setting up ----

static void require(lua_State *L, const char *name, lua_CFunction open) {
    lua_pushcfunction(L, open);
    lua_pushstring(L, name);
    lua_call(L, 1, 1);
    luaL_findtable(L, LUA_REGISTRYINDEX, "_LOADED", 1);
    lua_pushvalue(L, -2);
    lua_setfield(L, -2, name);
    lua_pop(L, 1);
    lua_setglobal(L, name);
}

// Ends the script when it has used its steps, also for a coroutine: those inherit the hook.
static void count_step(lua_State *L, lua_Debug *ar) {
    (void)ar;
    Script *s = script_of(L);
    if (s->steps++ < s->most_steps) return;
    s->is_spent = 1;
    lua_settop(L, 0);
    lua_pushlightuserdata(L, (void *)&SPENT_ERROR);
    lua_rawget(L, LUA_REGISTRYINDEX);
    lua_error(L);
}

static int ask_spent(lua_State *L) {
    lua_pushboolean(L, script_of(L)->is_spent);
    return 1;
}

static int spent_text(lua_State *L) {
    lua_pushliteral(L, "runtime error: " SPENT);
    return 1;
}

// A script that catches errors must not go on after its last step.
static const char GUARD[] =
    "\n"
    "local spent, message = ...\n"
    "local raise, catch, handled = error, pcall, xpcall\n"
    "local function guard(...)\n"
    "    if spent() then\n"
    "        raise(message, 0)\n"
    "    end\n"
    "    return ...\n"
    "end\n"
    "pcall = function(...) return guard(catch(...)) end\n"
    "xpcall = function(...) return guard(handled(...)) end\n"
    "if type(coroutine) == \"table\" and coroutine.resume then\n"
    "    local resume = coroutine.resume\n"
    "    coroutine.resume = function(...) return guard(resume(...)) end\n"
    "end\n";

static int set_up(lua_State *L) {
    const int *step_instructions = lua_touserdata(L, 1);
    require(L, "_G", luaopen_base);

    lua_pushlightuserdata(L, (void *)&SPENT_ERROR);
    lua_newuserdata(L, HELD_BY_MLUA);
    lua_createtable(L, 0, 3);
    lua_pushboolean(L, 0);
    lua_setfield(L, -2, "__metatable");
    lua_pushcfunction(L, spent_text);
    lua_setfield(L, -2, "__tostring");
    lua_pushliteral(L, "error");
    lua_setfield(L, -2, "__type");
    lua_setmetatable(L, -2);
    lua_rawset(L, LUA_REGISTRYINDEX);

    require(L, LUA_TABLIBNAME, luaopen_table);
    require(L, LUA_STRLIBNAME, luaopen_string);
    require(L, LUA_MATHLIBNAME, luaopen_math);
    static const char *const REMOVED[] = {"dofile", "loadfile", "print"};
    for (int n = 0; n < 3; n++) {
        lua_pushstring(L, REMOVED[n]);
        lua_pushnil(L);
        lua_rawset(L, LUA_GLOBALSINDEX);
    }
    lua_sethook(L, count_step, LUA_MASKCOUNT, *step_instructions);
    if (luaL_loadbuffer(L, GUARD, sizeof GUARD - 1, "define instruction limit")) return lua_error(L);
    lua_pushcfunction(L, ask_spent);
    lua_pushliteral(L, SPENT);
    lua_call(L, 2, 0);
    return 0;
}

void bp_lua_close(uint64_t lua) {
    Script *s = (Script *)(uintptr_t)lua;
    if (s->lua) lua_close(s->lua);
    free(s->result);
    free(s);
}

// 0 when there is no memory for it.
uint64_t bp_lua_open(uint64_t memory_bytes, uint32_t step_instructions, uint32_t steps) {
    Script *s = calloc(1, sizeof *s);
    if (!s) return 0;
    s->limit = memory_bytes;
    s->limit_is_off = 1;
    s->most_steps = steps;
    s->lua = lua_newstate(allocate, s);
    int instructions = (int)step_instructions;
    if (!s->lua || guarded(s, set_up, &instructions)) {
        bp_lua_close((uint64_t)(uintptr_t)s);
        return 0;
    }
    lua_settop(s->lua, 0);
    s->limit_is_off = 0;
    return (uint64_t)(uintptr_t)s;
}

uint64_t bp_lua_used(uint64_t lua) { return ((Script *)(uintptr_t)lua)->used; }
int32_t bp_lua_is_spent(uint64_t lua) { return ((Script *)(uintptr_t)lua)->is_spent; }
uint64_t bp_lua_result_len(uint64_t lua) { return ((Script *)(uintptr_t)lua)->result_len; }

void bp_lua_result(uint64_t lua, unsigned char *out, size_t room) {
    Script *s = (Script *)(uintptr_t)lua;
    size_t len = s->result_len < room ? s->result_len : room;
    if (len) memcpy(out, s->result, len);
}

// ---- Running ----

typedef struct {
    const char *source;
    size_t len;
    const char *name;
} Chunk;

static int load_chunk(lua_State *L) {
    const Chunk *chunk = lua_touserdata(L, 1);
    lua_settop(L, 0);
    lua_pushinteger(L, luaL_loadbuffer(L, chunk->source, chunk->len, chunk->name));
    return 2;
}

int32_t bp_lua_run(uint64_t lua, const unsigned char *source, size_t len, const char *name) {
    Script *s = (Script *)(uintptr_t)lua;
    lua_State *L = s->lua;
    Chunk chunk = {len ? (const char *)source : "", len, name};
    int failed = guarded(s, load_chunk, &chunk);
    if (failed) return failed;
    int status = (int)lua_tointeger(L, -1);
    lua_pop(L, 1);
    if (status) return told(s, status);
    // The handler still lies below the chunk.
    status = lua_pcall(L, 0, LUA_MULTRET, 1);
    if (status) return told(s, status);
    lua_settop(L, 0);
    return DONE;
}

// ---- Values out and in ----
//
// A value is a byte for its kind and what belongs to it. Tables have numbers in the order in which they are met.

enum { NIL, FALSE_VALUE, TRUE_VALUE, NUMBER, TEXT, TABLE, FUNCTION, THREAD, USERDATA, LIGHT_USERDATA, ERROR_VALUE };

// Stack 1 has the number of each table met, stack 2 the tables by number.
static void put_value(lua_State *L, Script *s, int at) {
    switch (lua_type(L, at)) {
    case LUA_TBOOLEAN: put_byte(s, lua_toboolean(L, at) ? TRUE_VALUE : FALSE_VALUE); break;
    case LUA_TNUMBER: {
        double number = lua_tonumber(L, at);
        put_byte(s, NUMBER);
        put(s, &number, 8);
        break;
    }
    case LUA_TSTRING: {
        size_t len;
        const char *text = lua_tolstring(L, at, &len);
        put_byte(s, TEXT);
        put_u32(s, (uint32_t)len);
        put(s, text, len);
        break;
    }
    case LUA_TTABLE: {
        lua_pushvalue(L, at);
        lua_rawget(L, 1);
        uint32_t number = (uint32_t)lua_tonumber(L, -1);
        if (lua_isnil(L, -1)) {
            number = (uint32_t)lua_objlen(L, 2);
            lua_pushvalue(L, at < 0 ? at - 1 : at);
            lua_pushnumber(L, number);
            lua_rawset(L, 1);
            lua_pushvalue(L, at < 0 ? at - 1 : at);
            lua_rawseti(L, 2, (int)number + 1);
        }
        lua_pop(L, 1);
        put_byte(s, TABLE);
        put_u32(s, number);
        break;
    }
    case LUA_TFUNCTION: put_byte(s, FUNCTION); break;
    case LUA_TTHREAD: put_byte(s, THREAD); break;
    case LUA_TLIGHTUSERDATA: put_byte(s, LIGHT_USERDATA); break;
    case LUA_TUSERDATA: put_byte(s, is_spent_error(L, at) ? ERROR_VALUE : USERDATA); break;
    default: put_byte(s, NIL);
    }
}

static int walk(lua_State *L) {
    Script *s = script_of(L);
    const char *name = lua_touserdata(L, 1);
    lua_settop(L, 0);
    // What the walk itself needs is not the script's, but a metatable may run the script once more.
    s->limit_is_off = 1;
    lua_newtable(L);
    lua_newtable(L);
    s->limit_is_off = 0;
    lua_getfield(L, LUA_GLOBALSINDEX, name);
    s->limit_is_off = 1;
    lua_sethook(L, NULL, 0, 0);
    luaL_checkstack(L, 8, NULL);
    lua_pushstring(L, name);
    lua_rawget(L, LUA_GLOBALSINDEX);
    put_byte(s, !lua_isnil(L, -1));
    lua_pop(L, 1);
    put_value(L, s, 3);
    lua_pop(L, 1);
    for (int n = 1; n <= (int)lua_objlen(L, 2); n++) {
        lua_rawgeti(L, 2, n);
        lua_pushnil(L);
        while (lua_next(L, 3)) {
            put_byte(s, TRUE_VALUE);
            put_value(L, s, 4);
            put_value(L, s, 5);
            lua_settop(L, 4);
        }
        put_byte(s, NIL);
        // What answers for keys it doesn't have.
        if (lua_getmetatable(L, 3)) {
            lua_pushliteral(L, "__index");
            lua_rawget(L, 4);
            put_value(L, s, 5);
        } else {
            put_byte(s, NIL);
        }
        lua_settop(L, 2);
    }
    return 0;
}

// Puts a global with every table that can be reached from it into `result`.
int32_t bp_lua_take(uint64_t lua, const char *name) {
    Script *s = (Script *)(uintptr_t)lua;
    lua_State *L = s->lua;
    lua_Hook hook = lua_gethook(L);
    int mask = lua_gethookmask(L), count = lua_gethookcount(L);
    s->result_len = 0;
    int status = guarded(s, walk, (void *)name);
    s->limit_is_off = 0;
    if (!lua_gethook(L)) lua_sethook(L, hook, mask, count);
    if (status) return status;
    lua_settop(L, 0);
    if (!s->result_failed) return DONE;
    s->result_failed = 0;
    s->result_len = 0;
    put(s, "not enough memory", 17);
    return MEMORY_ERROR;
}

typedef struct {
    const unsigned char *at;
    const char *name;
} Parcel;

static uint32_t take_u32(Parcel *p) {
    uint32_t number;
    memcpy(&number, p->at, 4);
    p->at += 4;
    return number;
}

// Stack 1 has the tables by number.
static void push_value(lua_State *L, Parcel *p) {
    switch (*p->at++) {
    case FALSE_VALUE: lua_pushboolean(L, 0); break;
    case TRUE_VALUE: lua_pushboolean(L, 1); break;
    case NUMBER: {
        double number;
        memcpy(&number, p->at, 8);
        p->at += 8;
        lua_pushnumber(L, number);
        break;
    }
    case TEXT: {
        uint32_t len = take_u32(p);
        lua_pushlstring(L, (const char *)p->at, len);
        p->at += len;
        break;
    }
    case TABLE: lua_rawgeti(L, 1, (int)take_u32(p) + 1); break;
    default: lua_pushnil(L);
    }
}

static int build(lua_State *L) {
    Parcel *p = lua_touserdata(L, 1);
    lua_settop(L, 0);
    int tables = (int)take_u32(p);
    lua_newtable(L);
    for (int n = 1; n <= tables; n++) {
        lua_newtable(L);
        lua_rawseti(L, 1, n);
    }
    for (int n = 1; n <= tables; n++) {
        lua_rawgeti(L, 1, n);
        for (uint32_t left = take_u32(p); left > 0; left--) {
            push_value(L, p);
            push_value(L, p);
            lua_rawset(L, 2);
        }
        lua_settop(L, 1);
    }
    lua_pushstring(L, p->name);
    push_value(L, p);
    lua_rawset(L, LUA_GLOBALSINDEX);
    return 0;
}

// Sets a global. `parcel` is the number of tables, for each of them how many entries it has and those, and the value.
int32_t bp_lua_give(uint64_t lua, const unsigned char *parcel, const char *name) {
    Script *s = (Script *)(uintptr_t)lua;
    Parcel p = {parcel, name};
    int status = guarded(s, build, &p);
    lua_settop(s->lua, 0);
    return status;
}
