#include "api.h"
#include "../theme/api.h"

int draw(int depth) { return depth <= 0 ? 0 : color(depth - 1); }
