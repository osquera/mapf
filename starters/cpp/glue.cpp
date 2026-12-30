// Connects solve() in solver.cpp to the arena. You shouldn't need to change this.

#include <algorithm>
#include <cstdlib>

#include "bindings/mapf_solver.h"
#include "solver.h"

// The generated code frees what we return, so it has to come from malloc.
template <typename T>
static T* allocate(size_t count) {
    T* result = static_cast<T*>(malloc(std::max<size_t>(count, 1) * sizeof(T)));
    if (!result) abort();
    return result;
}

static std::vector<Cell> cells(const exports_mapf_solver_solver_list_coordinate_t* list) {
    std::vector<Cell> result;
    for (size_t i = 0; i < list->len; i++) result.push_back({list->ptr[i].x, list->ptr[i].y});
    return result;
}

bool exports_mapf_solver_solver_solve(mapf_solver_list_u8_t* map_data, uint32_t width,
                                      uint32_t height,
                                      exports_mapf_solver_solver_list_coordinate_t* starts,
                                      exports_mapf_solver_solver_list_coordinate_t* goals,
                                      exports_mapf_solver_solver_list_path_t* ret,
                                      mapf_solver_string_t* err) {
    const Map map = {width, height, {map_data->ptr, map_data->ptr + map_data->len}};
    const auto paths = solve(map, cells(starts), cells(goals));
    if (!paths) {
        mapf_solver_string_dup(err, "The solver gave up");
        return false;
    }

    ret->len = paths->size();
    ret->ptr = allocate<exports_mapf_solver_solver_path_t>(ret->len);
    for (size_t i = 0; i < ret->len; i++) {
        const Path& path = (*paths)[i];
        auto& steps = ret->ptr[i].steps;
        steps.len = path.size();
        steps.ptr = allocate<mapf_solver_types_coordinate_t>(steps.len);
        for (size_t t = 0; t < steps.len; t++) steps.ptr[t] = {path[t].x, path[t].y};
    }
    return true;
}
