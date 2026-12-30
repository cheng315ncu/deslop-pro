import 'theme.dart';

int draw(int depth) => depth <= 0 ? 0 : color(depth - 1);
