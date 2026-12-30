#include "solver.h"

#include <queue>

static std::vector<uint32_t> neighbours(const Map& map, uint32_t cell) {
    const uint32_t w = map.width, x = cell % w;
    std::vector<uint32_t> result;
    auto add = [&](uint32_t c) {
        if (map.cells[c] == 1) result.push_back(c);
    };
    if (x > 0) add(cell - 1);
    if (x + 1 < w) add(cell + 1);
    if (cell >= w) add(cell - w);
    if (cell + w < map.cells.size()) add(cell + w);
    return result;
}

// Breadth-first search from the goal, then walk downhill from the start.
static std::optional<Path> shortest_path(const Map& map, Cell start, Cell goal) {
    std::vector<uint32_t> distance(map.cells.size(), UINT32_MAX);
    std::queue<uint32_t> queue;
    distance[map.index(goal)] = 0;
    queue.push(map.index(goal));
    while (!queue.empty()) {
        const uint32_t cell = queue.front();
        queue.pop();
        for (uint32_t n : neighbours(map, cell)) {
            if (distance[n] == UINT32_MAX) {
                distance[n] = distance[cell] + 1;
                queue.push(n);
            }
        }
    }

    uint32_t cell = map.index(start);
    if (distance[cell] == UINT32_MAX) return std::nullopt;
    Path path = {start};
    while (distance[cell] > 0) {
        for (uint32_t n : neighbours(map, cell)) {
            if (distance[n] < distance[cell]) {
                cell = n;
                break;
            }
        }
        path.push_back({cell % map.width, cell / map.width});
    }
    return path;
}

std::optional<std::vector<Path>> solve(const Map& map, const std::vector<Cell>& starts,
                                       const std::vector<Cell>& goals) {
    std::vector<Path> paths;
    for (size_t i = 0; i < starts.size(); i++) {
        // TODO: avoid the other agents
        auto path = shortest_path(map, starts[i], goals[i]);
        if (!path) return std::nullopt;
        paths.push_back(std::move(*path));
    }
    return paths;
}
