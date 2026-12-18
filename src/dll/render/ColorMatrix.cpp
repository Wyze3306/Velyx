#include "ColorMatrix.hpp"
#include "GraphicsCore.hpp"

namespace velyx {
namespace {
ColorMatrix grade(float scale, float offset, float saturation, float warmth,
                  std::uint32_t simulation = 0) {
    ColorMatrix out{};
    gfx::velyx_matrix(scale, offset, saturation, warmth, simulation, out.data());
    return out;
}
}

ColorMatrix multiply(const ColorMatrix& a, const ColorMatrix& b) {
    ColorMatrix out{};
    gfx::velyx_matrix_multiply(a.data(), b.data(), out.data());
    return out;
}

ColorMatrix saturationMatrix(float amount) { return grade(1, 0, amount, 0); }
ColorMatrix contrastMatrix(float amount) { return grade(amount, 0.5f * (1.f - amount), 1, 0); }
ColorMatrix warmthMatrix(float amount) { return grade(1, 0, 1, amount); }
ColorMatrix liftMatrix(float lift) { return grade(1.f - lift, lift, 1, 0); }
ColorMatrix gainMatrix(float gain) { return grade(gain, 0, 1, 0); }

ColorMatrix colourBlindMatrix(std::string_view kind) {
    if (kind == "Protanopia") return grade(1, 0, 1, 0, 1);
    if (kind == "Deuteranopia") return grade(1, 0, 1, 0, 2);
    if (kind == "Tritanopia") return grade(1, 0, 1, 0, 3);
    return kIdentityMatrix;
}

}
