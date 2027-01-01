#version 440

layout(location = 0) in vec2 v_texCoord;
layout(location = 1) in vec4 v_color;

layout(location = 0) out vec4 fragColor;

layout(binding = 1) uniform sampler2D u_fill;
layout(binding = 2) uniform sampler2D u_outline;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float u_time;
    float u_layoutWidth;
    float u_viewportWidth;
};

void main()
{
    float fillCoverage = texture(u_fill, v_texCoord).r;
    float outlineCoverage = texture(u_outline, v_texCoord).r;
    float fillAlpha = fillCoverage * v_color.a;
    float outlineAlpha = outlineCoverage * 0.8;
    float alpha = fillAlpha + outlineAlpha * (1.0 - fillAlpha);
    if (alpha <= 0.001)
        discard;
    vec3 premultipliedColor = v_color.rgb * fillAlpha;
    fragColor = vec4(premultipliedColor * qt_Opacity, alpha * qt_Opacity);
}
