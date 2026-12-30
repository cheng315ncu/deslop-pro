#include "api.hpp"
#include "../theme/api.hpp"

namespace demo { int draw(int depth) { return depth <= 0 ? 0 : color(depth - 1); } }
