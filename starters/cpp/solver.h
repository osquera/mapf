#pragma once

#include <cstdint>
#include <optional>
#include <vector>

struct Cell {
    uint32_t x, y;
};

struct Map {
    uint32_t width, height;
    std::vector<uint8_t> cells; // Row by row. 1 = free, 0 = blocked.

    uint32_t index(Cell c) const { return c.y * width + c.x; }
};

// An agent's cell at every timestep, from its start to its goal.
using Path = std::vector<Cell>;

// Returns one path per agent, in the same order as `starts`, or nothing to give up.
std::optional<std::vector<Path>> solve(const Map& map, const std::vector<Cell>& starts,
                                       const std::vector<Cell>& goals);
